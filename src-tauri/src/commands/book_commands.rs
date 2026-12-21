use tauri::{Manager, State};
use uuid::Uuid;

use crate::models::{Book, Bookmark, LastReading};
use crate::services::{BookImporter, JsonStorage};

/// 导入书籍命令
#[tauri::command]
pub async fn import_book(file_path: String, storage: State<'_, JsonStorage>) -> Result<Book, String> {
    let path = std::path::Path::new(&file_path);
    
    let book = BookImporter::import_book(path)
        .map_err(|e| format!("导入书籍失败: {}", e))?;
    
    // 保存到存储
    if let Err(e) = storage.add_book(book.clone()) {
        log::error!("保存书籍失败: {}", e);
    }
    
    Ok(book)
}

/// 批量导入目录命令
#[tauri::command]
pub async fn import_directory(dir_path: String, storage: State<'_, JsonStorage>) -> Result<Vec<Book>, String> {
    let path = std::path::Path::new(&dir_path);
    
    let books = BookImporter::import_directory(path)
        .map_err(|e| format!("批量导入失败: {}", e))?;

    // 批量保存
    for book in &books {
        if let Err(e) = storage.add_book(book.clone()) {
            log::error!("保存书籍失败: {}", e);
        }
    }

    Ok(books)
}

/// 获取所有书籍命令
#[tauri::command]
pub async fn get_all_books(storage: State<'_, JsonStorage>) -> Result<Vec<Book>, String> {
    storage.get_all_books()
        .map_err(|e| format!("获取书籍列表失败: {}", e))
}

/// 判断文件是否已在书架中（按文件路径）
#[tauri::command]
pub async fn is_book_on_shelf(file_path: String, storage: State<'_, JsonStorage>) -> Result<bool, String> {
    storage.find_book_by_path(&file_path)
        .map(|b| b.is_some())
        .map_err(|e| format!("查询书架失败: {}", e))
}

/// 从书架删除书籍命令（同时删除该书的书签；返回是否找到并删除）
#[tauri::command]
pub async fn remove_book(book_id: String, storage: State<'_, JsonStorage>) -> Result<bool, String> {
    let id = Uuid::parse_str(&book_id)
        .map_err(|e| format!("无效的书籍 ID: {}", e))?;
    storage.remove_book(id)
        .map_err(|e| format!("删除书籍失败: {}", e))
}

/// 添加书签命令
/// 书签独立于书架：以 file_path 为主标识，未入书架的文件也能加书签，不自动登记
#[tauri::command]
pub async fn add_bookmark(
    book_id: Option<String>,
    file_path: Option<String>,
    page: i32,
    note: Option<String>,
    position: Option<String>,
    storage: State<'_, JsonStorage>,
) -> Result<Bookmark, String> {
    let fp = file_path
        .clone()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "缺少 filePath，无法添加书签".to_string())?;

    // 仅当文件已在书架中时记录 book_id（优先用传入的 book_id，否则按 file_path 查找）
    let resolved_id = book_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| Uuid::parse_str(s).ok())
        .or_else(|| {
            storage
                .find_book_by_path(&fp)
                .ok()
                .flatten()
                .map(|b| b.id)
        });

    let bookmark = Bookmark {
        id: Uuid::new_v4(),
        book_id: resolved_id,
        file_path: Some(fp),
        page,
        position: position.filter(|s| !s.is_empty()),
        note,
        created_at: chrono::Utc::now(),
    };

    storage.add_bookmark(bookmark.clone())
        .map_err(|e| format!("添加书签失败: {}", e))?;

    Ok(bookmark)
}

/// 获取书签列表命令
/// 优先按 file_path 查（未入书架的文件也能有书签）；路径为空时按 book_id 查
#[tauri::command]
pub async fn get_bookmarks(
    book_id: Option<String>,
    file_path: Option<String>,
    storage: State<'_, JsonStorage>,
) -> Result<Vec<Bookmark>, String> {
    let mut marks = if let Some(fp) = file_path.as_deref().filter(|s| !s.is_empty()) {
        storage.get_bookmarks_by_path(fp)
            .map_err(|e| format!("获取书签失败: {}", e))?
    } else if let Some(id) = book_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| Uuid::parse_str(s).ok())
    {
        storage.get_bookmarks(id)
            .map_err(|e| format!("获取书签失败: {}", e))?
    } else {
        Vec::new()
    };
    marks.sort_by_key(|b| b.page);
    Ok(marks)
}

/// 删除书签命令
#[tauri::command]
pub async fn delete_bookmark(bookmark_id: String, storage: State<'_, JsonStorage>) -> Result<bool, String> {
    let id = Uuid::parse_str(&bookmark_id)
        .map_err(|e| format!("无效的书签 ID: {}", e))?;
    storage.delete_bookmark(id)
        .map_err(|e| format!("删除书签失败: {}", e))
}

/// 读取 TXT 文件内容命令（自动检测编码）
#[tauri::command]
pub async fn read_txt_file(file_path: String) -> Result<TextContent, String> {
    let buffer = read_file_bytes(&file_path)?;
    let decoded = crate::utils::detect_and_decode(&buffer);
    log::info!("读取文件 {} 使用编码: {}", file_path, decoded.encoding);

    Ok(TextContent {
        content: decoded.text,
        encoding: decoded.encoding.to_string(),
    })
}

/// 按扩展名分流读取：txt 走编码检测；html/doc/docx/epub 抽取为纯文本
#[tauri::command]
pub async fn read_book_file(file_path: String) -> Result<TextContent, String> {
    let path = std::path::Path::new(&file_path);
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "txt" => read_txt_file(file_path).await,
        "html" | "htm" | "doc" | "docx" | "epub" => {
            let extracted = crate::services::extract_text::extract(path)
                .map_err(|e| format!("读取文件失败: {}", e))?;
            Ok(TextContent {
                content: extracted.text,
                encoding: extracted.format.to_string(),
            })
        }
        _ => Err(format!("不支持的文件格式: {}", ext)),
    }
}

/// 读取 TXT 文件内容命令（手动指定编码，用于自动检测不准时切换）
#[tauri::command]
pub async fn read_txt_file_with_encoding(file_path: String, encoding: String) -> Result<TextContent, String> {
    let buffer = read_file_bytes(&file_path)?;
    let decoded = crate::utils::decode_with_label(&buffer, &encoding);

    Ok(TextContent {
        content: decoded.text,
        encoding: decoded.encoding.to_string(),
    })
}

/// 读取文件原始字节
fn read_file_bytes(file_path: &str) -> Result<Vec<u8>, String> {
    use std::fs;
    use std::io::Read;

    let path = std::path::Path::new(file_path);

    if !path.exists() {
        return Err(format!("文件不存在: {}", file_path));
    }

    let mut file = fs::File::open(path)
        .map_err(|e| format!("无法打开文件: {}", e))?;

    let mut buffer = Vec::new();
    file.read_to_end(&mut buffer)
        .map_err(|e| format!("无法读取文件: {}", e))?;

    Ok(buffer)
}

/// 文本读取结果（含检测到的编码名）
#[derive(serde::Serialize)]
pub struct TextContent {
    pub content: String,
    pub encoding: String,
}

/// 文件树节点（用于左侧文件树侧边栏）
#[derive(serde::Serialize)]
pub struct FileNode {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub children: Option<Vec<FileNode>>,
}

const SUPPORTED_EXTS: [&str; 8] = ["txt", "html", "htm", "doc", "docx", "epub", "mobi", "pdf"];
const MAX_TREE_NODES: usize = 5000;

/// 递归扫描目录，构建文件树（仅保留可读文件，目录优先排序）
#[tauri::command]
pub async fn scan_directory(dir_path: String) -> Result<Vec<FileNode>, String> {
    let root = std::path::Path::new(&dir_path);
    if !root.is_dir() {
        return Err(format!("目录不存在或不是目录: {}", dir_path));
    }
    let mut count = 0usize;
    let mut nodes = scan_dir(root, &mut count, 0);
    nodes.sort_by(|a, b| node_cmp(a, b));
    Ok(nodes)
}

fn node_cmp(a: &FileNode, b: &FileNode) -> std::cmp::Ordering {
    match (a.is_dir, b.is_dir) {
        (true, false) => std::cmp::Ordering::Less,
        (false, true) => std::cmp::Ordering::Greater,
        _ => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
    }
}

fn scan_dir(dir: &std::path::Path, count: &mut usize, depth: usize) -> Vec<FileNode> {
    if depth > 20 || *count >= MAX_TREE_NODES {
        return Vec::new();
    }
    let mut nodes = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return nodes;
    };
    for entry in entries.flatten() {
        if *count >= MAX_TREE_NODES {
            break;
        }
        let path = entry.path();
        let Ok(ft) = entry.file_type() else { continue };
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if name.starts_with('.') {
            continue; // 跳过隐藏文件/目录
        }
        if ft.is_dir() {
            *count += 1;
            let children = scan_dir(&path, count, depth + 1);
            nodes.push(FileNode {
                name: name.to_string(),
                path: path.to_string_lossy().to_string(),
                is_dir: true,
                children: if children.is_empty() { None } else { Some(children) },
            });
        } else if ft.is_file() {
            let is_supported = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| SUPPORTED_EXTS.contains(&e.to_lowercase().as_str()))
                .unwrap_or(false);
            if is_supported {
                *count += 1;
                nodes.push(FileNode {
                    name: name.to_string(),
                    path: path.to_string_lossy().to_string(),
                    is_dir: false,
                    children: None,
                });
            }
        }
    }
    nodes.sort_by(node_cmp);
    nodes
}

/// 保存阅读进度命令（滚动/翻页时防抖调用，退出前也会调用一次）
/// book_id 可选：没有时按 filePath 查找书架记录；未入书架时只更新 last_reading，不自动登记
#[tauri::command]
pub async fn save_reading_progress(
    book_id: Option<String>,
    file_path: String,
    title: String,
    page: i32,
    total_pages: i32,
    progress: f64,
    position: String,
    storage: State<'_, JsonStorage>,
) -> Result<(), String> {
    let resolved_id = book_id
        .as_deref()
        .filter(|s| !s.is_empty())
        .and_then(|s| Uuid::parse_str(s).ok());
    storage
        .update_reading_progress(resolved_id, &file_path, &title, page, total_pages, progress, &position)
        .map_err(|e| format!("保存阅读进度失败: {}", e))
}

/// 获取上次阅读会话命令（启动时判断是否自动恢复阅读现场）
#[tauri::command]
pub async fn get_last_reading(storage: State<'_, JsonStorage>) -> Result<Option<LastReading>, String> {
    storage.get_last_reading().map_err(|e| format!("读取上次阅读记录失败: {}", e))
}

/// 清除上次阅读会话命令（返回书架时调用，避免下次启动直接跳进阅读页）
#[tauri::command]
pub async fn clear_last_reading(storage: State<'_, JsonStorage>) -> Result<(), String> {
    storage.clear_last_reading().map_err(|e| format!("清除上次阅读记录失败: {}", e))
}

/// 获取书籍详情命令
#[tauri::command]
pub async fn get_book(book_id: String, storage: State<'_, JsonStorage>) -> Result<Book, String> {
    let books = storage.get_all_books()
        .map_err(|e| format!("获取书籍失败: {}", e))?;
    
    let book = books.into_iter()
        .find(|b| b.id.to_string() == book_id)
        .ok_or_else(|| format!("书籍不存在: {}", book_id))?;
    
    Ok(book)
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_scan_real_dir() {
        let dir = r"H:/Jpan/FICTION";
        if !std::path::Path::new(dir).is_dir() {
            eprintln!("测试目录不存在，跳过: {}", dir);
            return;
        }
        let mut count = 0usize;
        let mut nodes = scan_dir(std::path::Path::new(dir), &mut count, 0);
        nodes.sort_by(node_cmp);
        fn dump(nodes: &[FileNode], depth: usize) {
            for n in nodes {
                println!("{}{} {}", "  ".repeat(depth), if n.is_dir { "[DIR] " } else { "[FILE]" }, n.name);
                if let Some(children) = &n.children { dump(children, depth + 1); }
            }
        }
        dump(&nodes, 0);
        assert!(!nodes.is_empty(), "应扫描到节点");
        // 顶层应至少包含 空屋.txt
        assert!(nodes.iter().any(|n| n.name == "空屋.txt"), "应包含 空屋.txt");
    }
}
