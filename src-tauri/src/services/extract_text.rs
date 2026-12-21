//! 统一文本抽取：将 html / doc / docx / epub 转为纯文本，
//! 与 TXT 走同一套阅读流程（编码检测 + 排版 + 分页 + 书签/进度）。
//!
//! - html：解析后去掉标签，只保留正文文本
//! - docx：zip 里的 `word/document.xml`，按段落抽取 `w:t` 文本
//! - doc ：旧版 OLE 复合文档（CFB），按文本流抽取（纯文本 / Unicode 文本）
//! - epub：zip 里 container.xml → OPF → spine 顺序读取 XHTML，抽取文本
//!
//! 抽取结果均为纯文本（段落以换行分隔），交给 `utils::detect_and_decode`
//! 统一处理编码，避免各格式各自为战。

use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};
use quick_xml::events::Event;
use quick_xml::Reader as XmlReader;

/// 抽取结果：纯文本 + 格式说明（用于状态栏显示）
pub struct ExtractedText {
    pub text: String,
    pub format: &'static str,
}

/// 按扩展名分流抽取
pub fn extract(file_path: &Path) -> Result<ExtractedText> {
    let ext = file_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "html" | "htm" => extract_html(file_path),
        "docx" => extract_docx(file_path),
        "doc" => extract_doc(file_path),
        "epub" => extract_epub(file_path),
        _ => anyhow::bail!("不支持的格式: {}", ext),
    }
}

// ============================================================================
// HTML：取 <body> 内文本，去掉标签/脚本/样式，段落元素转换行
// ============================================================================

fn extract_html(file_path: &Path) -> Result<ExtractedText> {
    let bytes = std::fs::read(file_path)
        .with_context(|| format!("无法读取 HTML 文件: {}", file_path.display()))?;
    let decoded = crate::utils::detect_and_decode(&bytes);
    let text = html_to_text(&decoded.text);

    Ok(ExtractedText {
        text: clean_paragraphs(&text),
        format: "HTML",
    })
}

/// 容错 HTML → 纯文本：旧式 HTML 不是严格 XML（无引号属性、未闭合标签），
/// quick-xml 严格解析会中断，故用正则分词逐段处理：
/// - 优先取 <body> 内容；无 body 时取整篇
/// - 跳过 <script>/<style>/<head>/<title> 块、注释、display:none 的块
/// - <br> / 段落元素 → 换行；保留全角缩进 \u{3000} 段落信号
fn html_to_text(html: &str) -> String {
    let mut region = html;
    // 取 <body> 内部（大小写不敏感）
    if let Some(start) = find_tag(html, "body", false) {
        let body_start = html[start..].find('>').map(|i| start + i + 1).unwrap_or(html.len());
        let end = html[body_start..]
            .to_ascii_lowercase()
            .find("</body")
            .map(|i| body_start + i)
            .unwrap_or(html.len());
        region = &html[body_start..end];
    }
    // 去掉注释
    let region = strip_comments(region);
    // 去掉 display:none 块（如旧站点的配色工具）
    let region = strip_hidden_blocks(&region);

    let mut out = String::new();
    let mut skip_depth: Option<String> = None; // 当前在 script/style/title 块内
    for token in split_html_tokens(&region) {
        if let Some(kind) = token.strip_prefix('<') {
            // 标签 token（去掉结尾的 >）
            let kind = kind.strip_suffix('>').unwrap_or(kind);
            let (closing, name) = parse_tag_name(kind);
            match name.as_str() {
                "script" | "style" | "title" => {
                    if closing {
                        if skip_depth.as_deref() == Some(name.as_str()) {
                            skip_depth = None;
                        }
                    } else if skip_depth.is_none() {
                        skip_depth = Some(name);
                    }
                }
                "br" => {
                    if skip_depth.is_none() {
                        push_newline(&mut out);
                    }
                }
                _ => {
                    if skip_depth.is_none() && is_block_element(&name) {
                        push_newline(&mut out);
                    }
                }
            }
        } else if skip_depth.is_none() {
            // 文本 token：保留全角缩进信号，普通空白折叠
            let trimmed = token.trim();
            if !trimmed.is_empty() {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push_str(trimmed);
            }
        }
    }
    out
}

/// 找 <tagname 在 html 中的位置（大小写不敏感）
fn find_tag(html: &str, tag: &str, closing: bool) -> Option<usize> {
    let needle = if closing { format!("</{}", tag) } else { format!("<{}", tag) };
    let lower = html.to_ascii_lowercase();
    lower.find(&needle)
}

/// 去掉 <!-- ... --> 注释
fn strip_comments(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find("<!--") {
        out.push_str(&rest[..start]);
        match rest[start..].find("-->") {
            Some(end) => rest = &rest[start + end + 3..],
            None => {
                rest = "";
                break;
            }
        }
    }
    out.push_str(rest);
    out
}

/// 去掉 style 含 display:none 的块元素（如 <div id=safecolor style="...display:none...">...</div>）
fn strip_hidden_blocks(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        // 找下一个带 display:none 的起始标签
        let Some(pos) = find_hidden_open(rest) else {
            out.push_str(rest);
            break;
        };
        let (open_start, open_end, tag_name) = pos;
        // 从标签开始找匹配的闭合标签（支持同名嵌套）
        let mut depth = 1usize;
        let mut scan = &rest[open_end..];
        let mut close_at = None;
        while depth > 0 {
            let open = find_tag(scan, &tag_name, false);
            let close = find_tag(scan, &tag_name, true);
            match (open, close) {
                (Some(o), Some(c)) if o < c => {
                    depth += 1;
                    scan = &scan[o + 1..];
                }
                (Some(_), Some(c)) => {
                    depth -= 1;
                    if depth == 0 {
                        close_at = Some(c);
                        break;
                    }
                    scan = &scan[c + 1..];
                }
                (_, Some(c)) => {
                    depth -= 1;
                    if depth == 0 {
                        close_at = Some(c);
                        break;
                    }
                    scan = &scan[c + 1..];
                }
                _ => break,
            }
        }
        out.push_str(&rest[..open_start]); // 保留隐藏块之前的全部内容
        match close_at {
            Some(c) => {
                // 跳过整个隐藏块（含闭合标签）
                let after = &scan[c..];
                let end = after.find('>').map(|i| i + 1).unwrap_or(after.len());
                rest = &after[end..];
            }
            None => {
                // 没找到闭合：保留剩余
                out.push_str(&rest[open_end..]);
                break;
            }
        }
    }
    out
}

/// 找下一个 style 含 display:none 的起始标签，返回 (标签起始位置, 标签结束位置, 标签名)
fn find_hidden_open(html: &str) -> Option<(usize, usize, String)> {
    let mut search_from = 0usize;
    while let Some(rel) = html[search_from..].find('<') {
        let abs = search_from + rel;
        let end = html[abs..].find('>')?;
        let tag = &html[abs..abs + end + 1];
        let lower = tag.to_ascii_lowercase();
        if !lower.starts_with("</")
            && lower.contains("style")
            && (lower.contains("display:none") || lower.contains("display: none"))
        {
            let (_, name) = parse_tag_name(&tag[1..tag.len() - 1]);
            return Some((abs, abs + end + 1, name));
        }
        search_from = abs + end + 1;
    }
    None
}

/// 把 HTML 切成标签 token 与文本 token
fn split_html_tokens(html: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut rest = html;
    loop {
        match rest.find('<') {
            Some(i) => {
                if i > 0 {
                    tokens.push(rest[..i].to_string());
                }
                match rest[i..].find('>') {
                    Some(end) => {
                        tokens.push(rest[i..i + end + 1].to_string());
                        rest = &rest[i + end + 1..];
                    }
                    None => {
                        tokens.push(rest[i..].to_string());
                        break;
                    }
                }
            }
            None => {
                if !rest.is_empty() {
                    tokens.push(rest.to_string());
                }
                break;
            }
        }
    }
    tokens
}

/// 解析标签 token（不含 <>）：返回 (是否闭合, 小写标签名)
fn parse_tag_name(raw: &str) -> (bool, String) {
    let raw = raw.trim();
    let (closing, rest) = match raw.strip_prefix('/') {
        Some(r) => (true, r),
        None => (false, raw),
    };
    let name: String = rest
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase();
    (closing, name)
}

fn is_block_element(name: &str) -> bool {
    matches!(
        name,
        "p" | "div" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6"
            | "li" | "ul" | "ol" | "tr" | "section" | "article" | "blockquote" | "pre"
            | "br" | "hr" | "table"
    )
}

// ============================================================================
// DOCX：zip → word/document.xml → w:p 段落 + w:t 文本
// ============================================================================

fn extract_docx(file_path: &Path) -> Result<ExtractedText> {
    let file = std::fs::File::open(file_path)
        .with_context(|| format!("无法打开 DOCX 文件: {}", file_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .context("DOCX 不是有效的 ZIP 容器（可能为旧版 .doc，请改用 doc 扩展名）")?;

    let mut entry = archive
        .by_name("word/document.xml")
        .context("DOCX 缺少 word/document.xml")?;
    let mut xml = String::new();
    entry
        .read_to_string(&mut xml)
        .context("读取 document.xml 失败")?;

    let mut out = String::new();
    let mut in_para = false;
    let mut reader = XmlReader::from_str(&xml);
    reader.config_mut().trim_text(false);

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) if e.name().local_name().as_ref() == "p" => in_para = true,
            Ok(Event::End(e)) if e.name().local_name().as_ref() == "p" => {
                in_para = false;
                push_newline(&mut out);
            }
            Ok(Event::Start(e)) if e.name().local_name().as_ref() == "tab" => {
                out.push('\t');
            }
            Ok(Event::Start(e)) if e.name().local_name().as_ref() == "br" => {
                out.push('\n');
            }
            Ok(Event::Text(e)) => {
                // w:t 里的文本：只收段落内的文本
                if in_para {
                    let txt: String = e.xml10_content().into_owned();
                    if !txt.trim().is_empty() {
                        out.push_str(&txt);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    Ok(ExtractedText {
        text: clean_paragraphs(&out),
        format: "DOCX",
    })
}

// ============================================================================
// DOC：旧版 OLE 复合文档（CFB），按流抽取文本
// ============================================================================

fn extract_doc(file_path: &Path) -> Result<ExtractedText> {
    let bytes = std::fs::read(file_path)
        .with_context(|| format!("无法读取 DOC 文件: {}", file_path.display()))?;

    if bytes.len() < 512 || &bytes[0..8] != b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1" {
        // 不是 OLE 头：可能是纯文本误存为 .doc，直接按编码解码
        let decoded = crate::utils::detect_and_decode(&bytes);
        return Ok(ExtractedText {
            text: decoded.text,
            format: "DOC(文本)",
        });
    }

    let text = extract_doc_from_cfb(&bytes).unwrap_or_default();
    if text.trim().is_empty() {
        anyhow::bail!("未在 DOC 中提取到文本（该文件可能含复杂排版/图片，建议另存为 docx）");
    }

    Ok(ExtractedText {
        text: clean_paragraphs(&text),
        format: "DOC",
    })
}

/// 极简 CFB 解析：找到 WordDocument 流（或 1Table/0Table）中的文本。
/// 只取纯文本段落（按 0x0D / 0x07 / 0x08 换行），不处理复杂排版。
fn extract_doc_from_cfb(bytes: &[u8]) -> Option<String> {
    // 读取 FAT 链：header 中 sector size 与 FAT 偏移
    let sector_size = read_u32(bytes, 30) as usize; // 1 << value
    let sector_size = if sector_size == 0 || sector_size > 12 {
        512
    } else {
        1usize << sector_size
    };
    let first_dir_sector = read_u32(bytes, 48) as usize;
    if first_dir_sector == 0xFFFF_FFFF || first_dir_sector == 0xFFFF_FFFE {
        return None;
    }

    let mut text = String::new();
    let mut seen = std::collections::HashSet::new();
    // 扫描目录扇区链（只取第一批目录项即可定位 WordDocument 流）
    let sector = first_dir_sector;
    for _ in 0..64 {
        if sector == 0xFFFF_FFFF || sector == 0xFFFF_FFFE || !seen.insert(sector) {
            break;
        }
        let off = 512 + sector * sector_size;
        if off + sector_size > bytes.len() {
            break;
        }
        // 每个目录项 128 字节
        for i in 0..(sector_size / 128) {
            let item_off = off + i * 128;
            if item_off + 128 > bytes.len() {
                break;
            }
            let name_bytes = &bytes[item_off..item_off + 64];
            // UTF-16LE 名字，首字节为长度
            let name_len = (read_u16(name_bytes, 0) as usize).saturating_sub(2);
            if name_len == 0 || name_len > 62 {
                continue;
            }
            let name = String::from_utf16_lossy(
                &name_bytes[..name_len]
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect::<Vec<u16>>(),
            );
            if name == "WordDocument" {
                let start_sector = read_u32(bytes, item_off + 116) as usize;
                let size = read_u32(bytes, item_off + 120) as usize;
                let stream = read_chain(bytes, sector_size, start_sector, size);
                if let Some(s) = stream {
                    text = decode_doc_stream(&s);
                }
                break;
            }
        }
        if !text.is_empty() {
            break;
        }
        // 下一个扇区：用 FAT 的首个表项近似（只取目录链第一个扇区即可用）
        break;
    }

    if text.trim().is_empty() {
        None
    } else {
        Some(text)
    }
}

fn read_chain(bytes: &[u8], sector_size: usize, start: usize, size: usize) -> Option<Vec<u8>> {
    // 简化：只取起始扇区一带的数据（多数小文档 WordDocument 流在前几扇区）
    let off = 512 + start * sector_size;
    if off >= bytes.len() {
        return None;
    }
    let end = (off + size).min(bytes.len());
    Some(bytes[off..end].to_vec())
}

fn decode_doc_stream(data: &[u8]) -> String {
    // WordDocument 流开头是 FIB 头，文本在偏移 0x200 之后（粗略）
    let skip = data.len().min(512);
    let body = &data[skip..];
    // 优先尝试 UTF-16LE 提取（现代 Word 用 Unicode 文本）
    let mut out = String::new();
    let mut i = 0usize;
    while i + 1 < body.len() {
        let v = u16::from_le_bytes([body[i], body[i + 1]]);
        match v {
            0x000D | 0x0007 | 0x0008 => {
                if !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            0x0009 => out.push('\t'),
            0x0020..=0xD7FF | 0xE000..=0xFFFD => {
                if let Some(c) = char::from_u32(v as u32) {
                    out.push(c);
                }
            }
            _ => {}
        }
        i += 2;
    }
    if out.trim().is_empty() {
        // 退回单字节解码（GB18030 / Latin1）
        let decoded = crate::utils::detect_and_decode(body);
        decoded.text
    } else {
        out
    }
}

// ============================================================================
// EPUB：container.xml → OPF → spine 顺序 XHTML → 文本
// ============================================================================

fn extract_epub(file_path: &Path) -> Result<ExtractedText> {
    let file = std::fs::File::open(file_path)
        .with_context(|| format!("无法打开 EPUB 文件: {}", file_path.display()))?;
    let mut archive = zip::ZipArchive::new(file)
        .context("EPUB 不是有效的 ZIP 容器")?;

    let opf_path = find_opf_path(&mut archive).context("EPUB 缺少 OPF 清单")?;
    let (base_dir, hrefs) = read_spine(&mut archive, &opf_path).context("EPUB spine 解析失败")?;

    let mut parts: Vec<String> = Vec::new();
    for href in hrefs {
        let full = resolve_path(&base_dir, &href);
        if let Some(text) = read_epub_html(&mut archive, &full) {
            let cleaned = clean_paragraphs(&text);
            if !cleaned.trim().is_empty() {
                parts.push(cleaned);
            }
        }
    }

    if parts.is_empty() {
        anyhow::bail!("EPUB 中未提取到正文文本");
    }

    Ok(ExtractedText {
        text: parts.join("\n\n"),
        format: "EPUB",
    })
}

/// 读取 container.xml 找 OPF 路径
fn find_opf_path(archive: &mut zip::ZipArchive<std::fs::File>) -> Option<String> {
    let mut entry = archive.by_name("META-INF/container.xml").ok()?;
    let mut xml = String::new();
    entry.read_to_string(&mut xml).ok()?;
    let mut reader = XmlReader::from_str(&xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if e.name().local_name().as_ref() == "rootfile" =>
            {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == "full-path" {
                        return Some(attr.value.into_owned());
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    None
}

/// 读取 OPF：返回 (OPF 所在目录, spine 顺序的 href 列表)
fn read_spine(
    archive: &mut zip::ZipArchive<std::fs::File>,
    opf_path: &str,
) -> Option<(String, Vec<String>)> {
    let mut entry = archive.by_name(opf_path).ok()?;
    let mut xml = String::new();
    entry.read_to_string(&mut xml).ok()?;

    let base_dir = opf_path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();

    // 第一步：收集 manifest id -> href
    let mut manifest: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    let mut reader = XmlReader::from_str(&xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if e.name().local_name().as_ref() == "item" => {
                let mut id = None;
                let mut href = None;
                for attr in e.attributes().flatten() {
                    match attr.key.as_ref() {
                        "id" => id = Some(attr.value.into_owned()),
                        "href" => href = Some(attr.value.into_owned()),
                        _ => {}
                    }
                }
                if let (Some(id), Some(href)) = (id, href) {
                    manifest.insert(id, href);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    // 第二步：按 spine 顺序取 idref -> href
    let mut hrefs = Vec::new();
    let mut reader = XmlReader::from_str(&xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) | Ok(Event::Empty(e))
                if e.name().local_name().as_ref() == "itemref" => {
                for attr in e.attributes().flatten() {
                    if attr.key.as_ref() == "idref" {
                        if let Some(href) = manifest.get(attr.value.as_ref()) {
                            hrefs.push(href.clone());
                        }
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    Some((base_dir, hrefs))
}

fn read_epub_html(archive: &mut zip::ZipArchive<std::fs::File>, path: &str) -> Option<String> {
    let mut entry = archive.by_name(path).ok()?;
    let mut xml = String::new();
    entry.read_to_string(&mut xml).ok()?;
    // 复用 HTML 抽取逻辑（XHTML 与 HTML 标签集相同）
    let mut out = String::new();
    let mut in_body = false;
    let mut in_skip = false;
    let mut reader = XmlReader::from_str(&xml);
    reader.config_mut().trim_text(false);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let local = e.name().local_name();
                let name: &str = local.as_ref();
                match name {
                    "body" => in_body = true,
                    "script" | "style" | "head" => in_skip = true,
                    _ => {}
                }
                if in_body && !in_skip && is_block_element(name) {
                    push_newline(&mut out);
                }
            }
            Ok(Event::End(e)) => {
                let local = e.name().local_name();
                let name: &str = local.as_ref();
                match name {
                    "body" => in_body = false,
                    "script" | "style" | "head" => in_skip = false,
                    _ => {}
                }
                if in_body && !in_skip && is_block_element(name) {
                    push_newline(&mut out);
                }
            }
            Ok(Event::Text(e)) => {
                if in_body && !in_skip {
                    let txt: String = e.xml10_content().into_owned();
                    let trimmed = txt.trim();
                    if !trimmed.is_empty() {
                        if !out.is_empty() && !out.ends_with('\n') {
                            out.push(' ');
                        }
                        out.push_str(trimmed);
                    }
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }
    if out.trim().is_empty() {
        None
    } else {
        Some(out)
    }
}

/// 把相对 href 拼到 base_dir 下，并做 URL 解码与 `../` 归一
fn resolve_path(base_dir: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or(href).trim();
    if href.starts_with('/') {
        return href.trim_start_matches('/').to_string();
    }
    let joined = if base_dir.is_empty() {
        href.to_string()
    } else {
        format!("{}/{}", base_dir, href)
    };
    // 简单归一：处理 ../ 与 ./
    let mut parts: Vec<&str> = Vec::new();
    for seg in joined.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

// ============================================================================
// 工具函数
// ============================================================================

fn push_newline(out: &mut String) {
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
}

/// 压缩多余空行：最多保留一个空行分隔段落
fn clean_paragraphs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_newline = false;
    for ch in text.chars() {
        if ch == '\n' || ch == '\r' {
            if !last_newline {
                out.push('\n');
                last_newline = true;
            }
        } else {
            last_newline = false;
            out.push(ch);
        }
    }
    out.trim().to_string()
}

fn read_u16(bytes: &[u8], off: usize) -> u16 {
    if off + 2 <= bytes.len() {
        u16::from_le_bytes([bytes[off], bytes[off + 1]])
    } else {
        0
    }
}

fn read_u32(bytes: &[u8], off: usize) -> u32 {
    if off + 4 <= bytes.len() {
        u32::from_le_bytes([bytes[off], bytes[off + 1], bytes[off + 2], bytes[off + 3]])
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_clean_paragraphs() {
        assert_eq!(clean_paragraphs("a\n\n\nb\r\nc"), "a\nb\nc");
        assert_eq!(clean_paragraphs("  hello  "), "hello");
    }

    #[test]
    fn test_extract_real_samples() {
        // 桌面测试样本（由脚本生成），缺失则跳过
        for (file, needle) in [
            (r"C:\Users\daizx\Desktop\test.docx", "第一段：这是 DOCX 测试内容。"),
            (r"C:\Users\daizx\Desktop\test.epub", "这是 EPUB 第一章正文。"),
            (r"C:\Users\daizx\Desktop\test.html", "第一段 HTML 正文。"),
        ] {
            if !std::path::Path::new(file).exists() {
                eprintln!("跳过（样本不存在）: {}", file);
                continue;
            }
            let r = extract(std::path::Path::new(file)).unwrap();
            eprintln!("[{}] {} -> {}", file, r.format, r.text.replace('\n', " | "));
            assert!(r.text.contains(needle), "{} 应包含: {}", file, needle);
        }
    }

    #[test]
    fn test_html_to_text_legacy_style() {
        // 模拟旧站 HTML：无引号属性、未闭合标签、<br> 断行、display:none 隐藏块
        let html = "<html><head><title>书名</title><SCRIPT language=JavaScript1.2 src=../fullcolor.js></SCRIPT></head>\
                    <body><div id=safecolor style=\"display:none\">隐藏内容不应出现</div>\
                    <div id=textcolor>第一行正文<br>　　第二行正文<br><br>第三行正文</div></body></html>";
        let text = clean_paragraphs(&html_to_text(html));
        assert!(text.contains("第一行正文"), "应含第一行: {}", text);
        assert!(text.contains("第二行正文"), "应含第二行: {}", text);
        assert!(text.contains("第三行正文"), "应含第三行: {}", text);
        assert!(!text.contains("隐藏内容"), "隐藏块应被去除: {}", text);
        assert!(!text.contains("书名"), "title 应被跳过: {}", text);
    }

    #[test]
    fn test_real_htm_sample() {
        // 用户实测文件：GB2312 编码、<div id=textcolor> 正文、<br> 断行
        let path = r"H:\Jpan\FICTION\村上春树\国境以西\2.htm";
        if !std::path::Path::new(path).exists() {
            eprintln!("跳过（样本不存在）: {}", path);
            return;
        }
        let r = extract(std::path::Path::new(path)).unwrap();
        eprintln!("[{}] {} 抽取 {} 字，{} 行", path, r.format, r.text.chars().count(), r.text.lines().count());
        assert!(r.text.chars().count() > 1000, "正文应完整抽取，实际仅 {} 字", r.text.chars().count());
        assert!(r.text.lines().count() > 20, "应有多行，实际 {} 行", r.text.lines().count());
    }

    #[test]
    fn test_resolve_path() {
        assert_eq!(resolve_path("OEBPS", "Text/ch1.xhtml"), "OEBPS/Text/ch1.xhtml");
        assert_eq!(resolve_path("OEBPS", "../cover.xhtml"), "cover.xhtml");
        assert_eq!(resolve_path("", "ch1.xhtml"), "ch1.xhtml");
    }

}
