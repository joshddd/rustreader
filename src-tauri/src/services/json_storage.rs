use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use uuid::Uuid;

use crate::models::{Book, Bookmark, LastReading};

/// JSON 文件存储服务
pub struct JsonStorage {
    data_path: std::path::PathBuf,
}

/// 存储数据结构
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct StorageData {
    pub books: Vec<Book>,
    pub bookmarks: Vec<Bookmark>,
    /// 上次阅读会话（退出时保存，下次启动恢复）。旧数据文件没有此字段时缺省为 None
    #[serde(default)]
    pub last_reading: Option<LastReading>,
}

impl JsonStorage {
    /// 创建新的 JSON 存储
    pub fn new(data_path: &Path) -> Result<Self> {
        Ok(Self {
            data_path: data_path.to_path_buf(),
        })
    }

    /// 加载数据
    pub fn load(&self) -> Result<StorageData> {
        if !self.data_path.exists() {
            return Ok(StorageData::default());
        }

        let content = fs::read_to_string(&self.data_path)
            .with_context(|| format!("无法读取数据文件: {}", self.data_path.display()))?;

        let data: StorageData = serde_json::from_str(&content)
            .with_context(|| "无法解析数据文件")?;

        Ok(data)
    }

    /// 保存数据
    pub fn save(&self, data: &StorageData) -> Result<()> {
        // 确保目录存在
        if let Some(parent) = self.data_path.parent() {
            fs::create_dir_all(parent).ok();
        }

        let content = serde_json::to_string_pretty(data)
            .context("无法序列化数据")?;

        fs::write(&self.data_path, content)
            .with_context(|| format!("无法写入数据文件: {}", self.data_path.display()))?;

        Ok(())
    }

    /// 添加书籍（按文件路径去重：已在书架中则不重复插入，返回已有的记录）
    pub fn add_book(&self, book: Book) -> Result<Book> {
        let mut data = self.load()?;
        if let Some(existing) = data.books.iter().find(|b| b.file_path == book.file_path) {
            return Ok(existing.clone());
        }
        data.books.push(book.clone());
        self.save(&data)?;
        Ok(book)
    }

    /// 删除书籍（按 ID）：同时删除该书的书签；若上次阅读会话指向该书则清除
    pub fn remove_book(&self, book_id: Uuid) -> Result<bool> {
        let mut data = self.load()?;
        let before = data.books.len();
        data.books.retain(|b| b.id != book_id);
        let removed = data.books.len() < before;
        if removed {
            data.bookmarks.retain(|b| b.book_id != Some(book_id));
            if data.last_reading.as_ref().is_some_and(|r| r.book_id == Some(book_id)) {
                data.last_reading = None;
            }
            self.save(&data)?;
        }
        Ok(removed)
    }

    /// 获取所有书籍
    pub fn get_all_books(&self) -> Result<Vec<Book>> {
        let data = self.load()?;
        Ok(data.books)
    }

    /// 添加书签
    pub fn add_bookmark(&self, bookmark: Bookmark) -> Result<()> {
        let mut data = self.load()?;
        data.bookmarks.push(bookmark);
        self.save(&data)
    }

    /// 按书架 ID 获取书签（已入书架的文件）
    pub fn get_bookmarks(&self, book_id: Uuid) -> Result<Vec<Bookmark>> {
        let data = self.load()?;
        Ok(data.bookmarks.into_iter()
            .filter(|b| b.book_id == Some(book_id))
            .collect())
    }

    /// 按文件路径获取书签（未入书架的文件）
    pub fn get_bookmarks_by_path(&self, file_path: &str) -> Result<Vec<Bookmark>> {
        let data = self.load()?;
        Ok(data.bookmarks.into_iter()
            .filter(|b| b.file_path.as_deref() == Some(file_path))
            .collect())
    }

    /// 删除书签（按书签 ID），返回是否找到并删除
    pub fn delete_bookmark(&self, bookmark_id: Uuid) -> Result<bool> {
        let mut data = self.load()?;
        let before = data.bookmarks.len();
        data.bookmarks.retain(|b| b.id != bookmark_id);
        let removed = data.bookmarks.len() < before;
        if removed {
            self.save(&data)?;
        }
        Ok(removed)
    }

    /// 按 ID 查找书籍
    pub fn find_book_by_id(&self, book_id: Uuid) -> Result<Option<Book>> {
        let data = self.load()?;
        Ok(data.books.into_iter().find(|b| b.id == book_id))
    }

    /// 按文件路径查找书籍
    pub fn find_book_by_path(&self, file_path: &str) -> Result<Option<Book>> {
        let data = self.load()?;
        Ok(data.books.into_iter().find(|b| b.file_path == file_path))
    }

    /// 保存阅读进度：仅当文件已在书架中时更新其页码/进度/字符位置/最后阅读时间；
    /// 未入书架的文件不自动登记（书架只放用户精选的文件，见 import_book / import_directory）。
    /// 同时写入 last_reading 供下次启动恢复。
    pub fn update_reading_progress(
        &self,
        book_id: Option<Uuid>,
        file_path: &str,
        title: &str,
        page: i32,
        total_pages: i32,
        progress: f64,
        position: &str,
    ) -> Result<()> {
        let mut data = self.load()?;

        let idx = book_id.and_then(|id| data.books.iter().position(|b| b.id == id))
            .or_else(|| data.books.iter().position(|b| b.file_path == file_path));

        if let Some(i) = idx {
            let b = &mut data.books[i];
            b.current_page = Some(page);
            b.total_pages = Some(total_pages.max(0));
            b.reading_progress = progress;
            b.last_position = Some(position.to_string());
            b.last_read_at = Some(chrono::Utc::now());
        }

        data.last_reading = Some(LastReading {
            book_id: idx.map(|i| data.books[i].id),
            file_path: file_path.to_string(),
            title: title.to_string(),
            position: position.to_string(),
            page,
            progress,
        });

        self.save(&data)
    }

    /// 获取上次阅读会话（无则返回 None）
    pub fn get_last_reading(&self) -> Result<Option<LastReading>> {
        let data = self.load()?;
        Ok(data.last_reading)
    }

    /// 清除上次阅读会话（返回书架时调用，避免下次启动直接跳进阅读页）
    pub fn clear_last_reading(&self) -> Result<()> {
        let mut data = self.load()?;
        if data.last_reading.take().is_some() {
            self.save(&data)?;
        }
        Ok(())
    }
}