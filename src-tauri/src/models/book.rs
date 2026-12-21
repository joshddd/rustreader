use serde::{Deserialize, Serialize};
use chrono::{DateTime, Utc};
use uuid::Uuid;

/// 书籍信息模型
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Book {
    pub id: Uuid,
    pub title: String,
    pub author: Option<String>,
    pub file_path: String,
    pub file_format: BookFormat,
    pub file_size: i64,
    pub cover_path: Option<String>,
    pub added_at: DateTime<Utc>,
    pub last_read_at: Option<DateTime<Utc>>,
    pub reading_progress: f64, // 0.0 到 1.0
    pub total_pages: Option<i32>,
    pub current_page: Option<i32>,
    /// 上次阅读位置（全局字符位置的字符串形式，与书签 position 同一约定）
    #[serde(default)]
    pub last_position: Option<String>,
}

/// 书籍格式枚举
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub enum BookFormat {
    Txt,
    Html,
    Doc,
    Docx,
    Epub,
    Mobi,
    Pdf,
}

impl Book {
    pub fn new(title: String, file_path: String, file_format: BookFormat, file_size: i64) -> Self {
        Self {
            id: Uuid::new_v4(),
            title,
            author: None,
            file_path,
            file_format,
            file_size,
            cover_path: None,
            added_at: Utc::now(),
            last_read_at: None,
            reading_progress: 0.0,
            total_pages: None,
            current_page: None,
            last_position: None,
        }
    }
}

/// 书签模型
/// 书签独立于书架：未入书架的文件也能加书签，因此以 file_path 作为主标识，
/// book_id 仅在该文件已入书架时记录（缺省为 None）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Bookmark {
    pub id: Uuid,
    #[serde(default)]
    pub book_id: Option<Uuid>,
    #[serde(default)]
    pub file_path: Option<String>,
    pub page: i32,
    pub position: Option<String>,
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// 上次阅读会话：应用退出时保存的“当前打开的文件 + 字符位置 + 页码”，
/// 下次启动时用来自动恢复阅读现场
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LastReading {
    /// 书籍在书库中的 ID（文件树打开的书可能尚未登记，缺省为 None）
    pub book_id: Option<Uuid>,
    /// 文件路径（恢复时的主标识）
    pub file_path: String,
    pub title: String,
    /// 全局字符位置（恢复滚动到该字符处）
    pub position: String,
    /// 当时所在的页码
    pub page: i32,
    /// 阅读进度（0.0 到 1.0）
    pub progress: f64,
}

/// 阅读进度模型
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingProgress {
    pub book_id: Uuid,
    pub current_page: i32,
    pub total_pages: i32,
    pub progress_percentage: f64,
    pub last_read_at: DateTime<Utc>,
}

/// 阅读统计模型
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReadingStats {
    pub book_id: Uuid,
    pub total_reading_time: i64, // 秒
    pub pages_read: i32,
    pub sessions_count: i32,
    pub average_session_duration: f64, // 秒
}