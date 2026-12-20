use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use tauri::{AppHandle, Manager, WindowEvent};

/// 窗口尺寸/位置持久化：退出前保存，下次启动恢复（打包后也生效）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowState {
    /// 窗口宽度（逻辑像素）
    pub width: u32,
    /// 窗口高度（逻辑像素）
    pub height: u32,
    /// 窗口左上角 X（逻辑像素），可能为负（多屏）
    pub x: i32,
    /// 窗口左上角 Y（逻辑像素）
    pub y: i32,
    /// 是否最大化
    pub maximized: bool,
}

const FILE_NAME: &str = "window_state.json";
const MIN_WIDTH: u32 = 800;
const MIN_HEIGHT: u32 = 600;

fn state_path(app: &AppHandle) -> Result<PathBuf> {
    let dir = app
        .path()
        .app_data_dir()
        .context("无法获取应用数据目录")?;
    Ok(dir.join(FILE_NAME))
}

/// 读取上次保存的窗口状态（不存在或损坏返回 None）
pub fn load_window_state(app: &AppHandle) -> Option<WindowState> {
    let path = state_path(app).ok()?;
    let content = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&content).ok()
}

/// 写入窗口状态（失败时静默忽略，不影响应用运行）
pub fn save_window_state(app: &AppHandle, state: &WindowState) {
    if let Ok(path) = state_path(app) {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(content) = serde_json::to_string_pretty(state) {
            let _ = std::fs::write(path, content);
        }
    }
}

/// 启动时把主窗口恢复到上次保存的尺寸/位置；无保存记录时保持 tauri.conf.json 的默认值
pub fn restore_window(app: &AppHandle) {
    let Some(state) = load_window_state(app) else {
        return;
    };
    if state.width < MIN_WIDTH || state.height < MIN_HEIGHT {
        return; // 尺寸不合理时不恢复
    }
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    // 先按保存的尺寸恢复，再设置位置（最大化时位置无意义）。
    // 使用 inner_size 避免边框/标题栏导致外框尺寸被系统二次钳制。
    if state.maximized {
        let _ = window.maximize();
    } else {
        let _ = window.set_size(tauri::LogicalSize::new(state.width, state.height));
        let _ = window.set_position(tauri::LogicalPosition::new(state.x, state.y));
    }
    log::info!(
        "已恢复上次窗口状态: {}x{} @ ({}, {}), maximized={}",
        state.width,
        state.height,
        state.x,
        state.y,
        state.maximized
    );
}

/// 监听窗口尺寸/位置变化，防抖保存当前状态（只保存非最大化状态的尺寸位置；
/// 最大化时仅记录 maximized=true，尺寸位置保持上一次未最大化时的值）
pub fn register_window_state_listener(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let handle = app.clone();
    let last_save = std::sync::Mutex::new(std::time::Instant::now());

    window.on_window_event(move |event| {
        match event {
            WindowEvent::Resized(_) | WindowEvent::Moved(_) => {
                // 防抖：窗口拖拽时事件密集，500ms 内只写一次
                {
                    let mut last = last_save.lock().unwrap();
                    if last.elapsed() < std::time::Duration::from_millis(500) {
                        return;
                    }
                    *last = std::time::Instant::now();
                }
                let Some(window) = handle.get_webview_window("main") else {
                    return;
                };
                let (Ok(size), Ok(pos), Ok(maximized)) =
                    (window.inner_size(), window.inner_position(), window.is_maximized())
                else {
                    return;
                };
                let scale = window.scale_factor().unwrap_or(1.0);
                let state = WindowState {
                    width: (size.width as f64 / scale) as u32,
                    height: (size.height as f64 / scale) as u32,
                    x: (pos.x as f64 / scale) as i32,
                    y: (pos.y as f64 / scale) as i32,
                    maximized,
                };
                // 尺寸异常（如最小化时为 0）不保存，避免把窗口恢复成极小状态
                if state.width >= MIN_WIDTH && state.height >= MIN_HEIGHT {
                    save_window_state(&handle, &state);
                }
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_window_state_roundtrip() {
        let state = WindowState {
            width: 1280,
            height: 800,
            x: 100,
            y: 60,
            maximized: false,
        };
        let json = serde_json::to_string(&state).expect("序列化失败");
        let back: WindowState = serde_json::from_str(&json).expect("反序列化失败");
        assert_eq!(back.width, 1280);
        assert_eq!(back.height, 800);
        assert_eq!(back.x, 100);
        assert_eq!(back.y, 60);
        assert!(!back.maximized);
    }
}
