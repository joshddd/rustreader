mod commands;
mod models;
mod services;
mod utils;

use services::JsonStorage;
use std::path::PathBuf;
use tauri::Manager;

/// 获取数据存储路径
fn get_data_path(app: &tauri::App) -> PathBuf {
    app.path()
        .app_data_dir()
        .expect("无法获取应用数据目录")
        .join("books.json")
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // 初始化日志
    env_logger::init();

    // ============================================================
    // WebView2 渲染兼容修复
    // ------------------------------------------------------------
    // 在某些 Windows 环境中，WebView2 的多进程 renderer 子进程无法启动，
    // 导致窗口白屏（且 F12 开发者工具无响应）。
    // 强制使用单进程模式可绕过此问题，让 WebView 正常渲染。
    // 详见项目 README 的"故障排查"章节。
    // ============================================================
    if std::env::var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS").is_err() {
        // SAFETY: 此处在应用启动初期、创建任何 WebView 之前设置，无并发线程读取该变量。
        unsafe {
            std::env::set_var("WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS", "--single-process");
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            // 初始化 JSON 存储
            let data_path = get_data_path(app);

            // 确保数据目录存在
            if let Some(parent) = data_path.parent() {
                std::fs::create_dir_all(parent).ok();
            }

            let storage = JsonStorage::new(&data_path)
                .expect("无法初始化数据存储");

            // 将存储服务注入到应用状态
            app.manage(storage);

            // 恢复上次窗口尺寸/位置，并注册尺寸变化监听（打包后也生效）
            services::window_state::restore_window(app.handle());
            services::window_state::register_window_state_listener(app.handle());

            log::info!("Reader App 启动成功");
            log::info!("数据路径: {:?}", data_path);

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::import_book,
            commands::import_directory,
            commands::get_all_books,
            commands::is_book_on_shelf,
            commands::remove_book,
            commands::add_bookmark,
            commands::get_bookmarks,
            commands::delete_bookmark,
            commands::read_txt_file,
            commands::read_txt_file_with_encoding,
            commands::read_book_file,
            commands::scan_directory,
            commands::get_book,
            commands::save_reading_progress,
            commands::get_last_reading,
            commands::clear_last_reading,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
