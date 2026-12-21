use anyhow::{Context, Result};
use std::fs;
use std::path::Path;
use walkdir::WalkDir;

use crate::models::{Book, BookFormat};

/// 书籍导入服务
pub struct BookImporter;

impl BookImporter {
    /// 导入单个书籍文件
    pub fn import_book(file_path: &Path) -> Result<Book> {
        if !file_path.exists() {
            anyhow::bail!("文件不存在: {}", file_path.display());
        }

        let metadata = fs::metadata(file_path)
            .with_context(|| format!("无法读取文件元数据: {}", file_path.display()))?;

        let file_size = metadata.len() as i64;
        let file_name = file_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Unknown")
            .to_string();

        let file_format = Self::detect_format(file_path)?;

        let book = Book::new(file_name, file_path.to_string_lossy().to_string(), file_format, file_size);

        Ok(book)
    }

    /// 批量导入目录中的书籍
    pub fn import_directory(dir_path: &Path) -> Result<Vec<Book>> {
        if !dir_path.is_dir() {
            anyhow::bail!("路径不是目录: {}", dir_path.display());
        }

        let mut books = Vec::new();

        for entry in WalkDir::new(dir_path)
            .max_depth(2)
            .into_iter()
            .filter_map(|e| e.ok())
        {
            let path = entry.path();
            if path.is_file() {
                if let Ok(_format) = Self::detect_format(path) {
                    match Self::import_book(path) {
                        Ok(book) => books.push(book),
                        Err(e) => {
                            log::warn!("导入文件失败 {:?}: {}", path, e);
                        }
                    }
                }
            }
        }

        Ok(books)
    }

    /// 检测文件格式
    fn detect_format(path: &Path) -> Result<BookFormat> {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_lowercase())
            .unwrap_or_default();

        match extension.as_str() {
            "txt" => Ok(BookFormat::Txt),
            "html" | "htm" => Ok(BookFormat::Html),
            "doc" => Ok(BookFormat::Doc),
            "docx" => Ok(BookFormat::Docx),
            "epub" => Ok(BookFormat::Epub),
            "mobi" => Ok(BookFormat::Mobi),
            "pdf" => Ok(BookFormat::Pdf),
            _ => anyhow::bail!("不支持的文件格式: {}", extension),
        }
    }
}