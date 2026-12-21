use anyhow::{Context, Result};
use rusqlite::{Connection, params};
use std::path::Path;
use std::sync::Mutex;
use uuid::Uuid;

use crate::models::{Book, BookFormat, Bookmark, ReadingProgress};

/// 数据库服务（线程安全）
pub struct DatabaseService {
    conn: Mutex<Connection>,
}

impl DatabaseService {
    /// 初始化数据库
    pub fn new(db_path: &Path) -> Result<Self> {
        let conn = Connection::open(db_path)
            .with_context(|| format!("无法打开数据库: {}", db_path.display()))?;

        let service = Self {
            conn: Mutex::new(conn),
        };
        service.init_tables()?;

        Ok(service)
    }

    /// 创建数据表
    fn init_tables(&self) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        
        conn.execute(
            "CREATE TABLE IF NOT EXISTS books (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                author TEXT,
                file_path TEXT NOT NULL,
                file_format TEXT NOT NULL,
                file_size INTEGER NOT NULL,
                cover_path TEXT,
                added_at TEXT NOT NULL,
                last_read_at TEXT,
                reading_progress REAL DEFAULT 0.0,
                total_pages INTEGER,
                current_page INTEGER
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS bookmarks (
                id TEXT PRIMARY KEY,
                book_id TEXT NOT NULL,
                page INTEGER NOT NULL,
                position TEXT,
                note TEXT,
                created_at TEXT NOT NULL,
                FOREIGN KEY (book_id) REFERENCES books(id) ON DELETE CASCADE
            )",
            [],
        )?;

        conn.execute(
            "CREATE TABLE IF NOT EXISTS reading_progress (
                book_id TEXT PRIMARY KEY,
                current_page INTEGER NOT NULL,
                total_pages INTEGER NOT NULL,
                progress_percentage REAL NOT NULL,
                last_read_at TEXT NOT NULL,
                FOREIGN KEY (book_id) REFERENCES books(id) ON DELETE CASCADE
            )",
            [],
        )?;

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_books_title ON books(title)",
            [],
        )?;

        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_bookmarks_book_id ON bookmarks(book_id)",
            [],
        )?;

        Ok(())
    }

    /// 添加书籍
    pub fn add_book(&self, book: &Book) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        
        conn.execute(
            "INSERT INTO books (id, title, author, file_path, file_format, file_size, 
             cover_path, added_at, last_read_at, reading_progress, total_pages, current_page)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                book.id.to_string(),
                book.title,
                book.author,
                book.file_path,
                format!("{:?}", book.file_format),
                book.file_size,
                book.cover_path,
                book.added_at.to_rfc3339(),
                book.last_read_at.map(|d| d.to_rfc3339()),
                book.reading_progress,
                book.total_pages,
                book.current_page,
            ],
        )?;

        Ok(())
    }

    /// 获取所有书籍
    pub fn get_all_books(&self) -> Result<Vec<Book>> {
        let conn = self.conn.lock().unwrap();
        
        let mut stmt = conn.prepare(
            "SELECT id, title, author, file_path, file_format, file_size, 
             cover_path, added_at, last_read_at, reading_progress, total_pages, current_page
             FROM books ORDER BY added_at DESC",
        )?;

        let books = stmt
            .query_map([], |row| {
                let format_str: String = row.get(4)?;
                let format = match format_str.as_str() {
                    "Txt" => BookFormat::Txt,
                    "Epub" => BookFormat::Epub,
                    "Mobi" => BookFormat::Mobi,
                    "Pdf" => BookFormat::Pdf,
                    _ => BookFormat::Txt,
                };

                Ok(Book {
                    id: Uuid::parse_str(&row.get::<_, String>(0)?).unwrap(),
                    title: row.get(1)?,
                    author: row.get(2)?,
                    file_path: row.get(3)?,
                    file_format: format,
                    file_size: row.get(5)?,
                    cover_path: row.get(6)?,
                    added_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(7)?).unwrap().into(),
                    last_read_at: row.get::<_, Option<String>>(8)?.map(|s| chrono::DateTime::parse_from_rfc3339(&s).unwrap().into()),
                    reading_progress: row.get(9)?,
                    total_pages: row.get(10)?,
                    current_page: row.get(11)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(books)
    }

    /// 添加书签
    pub fn add_bookmark(&self, bookmark: &Bookmark) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        
        conn.execute(
            "INSERT INTO bookmarks (id, book_id, page, position, note, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                bookmark.id.to_string(),
                bookmark.book_id.map(|id| id.to_string()),
                bookmark.page,
                bookmark.position,
                bookmark.note,
                bookmark.created_at.to_rfc3339(),
            ],
        )?;

        Ok(())
    }

    /// 获取书籍的书签列表
    pub fn get_bookmarks(&self, book_id: Uuid) -> Result<Vec<Bookmark>> {
        let conn = self.conn.lock().unwrap();
        
        let mut stmt = conn.prepare(
            "SELECT id, book_id, page, position, note, created_at
             FROM bookmarks WHERE book_id = ?1 ORDER BY page",
        )?;

        let bookmarks = stmt
            .query_map(params![book_id.to_string()], |row| {
                Ok(Bookmark {
                    id: Uuid::parse_str(&row.get::<_, String>(0)?).unwrap(),
                    book_id: row.get::<_, Option<String>>(1)?.and_then(|s| Uuid::parse_str(&s).ok()),
                    file_path: None,
                    page: row.get(2)?,
                    position: row.get(3)?,
                    note: row.get(4)?,
                    created_at: chrono::DateTime::parse_from_rfc3339(&row.get::<_, String>(5)?).unwrap().into(),
                })
            })?
            .filter_map(|r| r.ok())
            .collect();

        Ok(bookmarks)
    }

    /// 更新阅读进度
    pub fn update_reading_progress(&self, progress: &ReadingProgress) -> Result<()> {
        let conn = self.conn.lock().unwrap();
        
        conn.execute(
            "INSERT OR REPLACE INTO reading_progress 
             (book_id, current_page, total_pages, progress_percentage, last_read_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                progress.book_id.to_string(),
                progress.current_page,
                progress.total_pages,
                progress.progress_percentage,
                progress.last_read_at.to_rfc3339(),
            ],
        )?;

        Ok(())
    }
}