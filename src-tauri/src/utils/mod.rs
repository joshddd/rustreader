// 工具函数模块

pub mod text_encoding;

pub use text_encoding::{decode_with_label, detect_and_decode, DecodedText};

/// 格式化文件大小
pub fn format_file_size(bytes: i64) -> String {
    const UNITS: &[&str] = &["B", "KB", "MB", "GB", "TB"];
    let mut size = bytes as f64;
    let mut unit_index = 0;

    while size >= 1024.0 && unit_index < UNITS.len() - 1 {
        size /= 1024.0;
        unit_index += 1;
    }

    format!("{:.2} {}", size, UNITS[unit_index])
}

/// 验证文件路径是否有效
pub fn validate_file_path(path: &str) -> bool {
    std::path::Path::new(path).exists()
}