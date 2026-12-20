//! 文本编码自动检测与解码
//!
//! 中文小说 TXT 常见编码为 GBK / GB18030，少数为 UTF-8、UTF-16、Big5、Shift-JIS。
//!
//! 性能设计：编码检测只分析文件开头的一小段样本（默认 64KB），
//! 确定编码后全文只解码一次，避免对整本书反复解码和遍历打分。

use encoding_rs::{Encoding, BIG5, EUC_JP, EUC_KR, GB18030, SHIFT_JIS, UTF_16BE, UTF_16LE, UTF_8};

/// 编码检测采样大小（字节）。中文编码在开头几 KB 即可可靠判定。
const SAMPLE_SIZE: usize = 64 * 1024;

/// 解码结果：文本内容 + 检测到的编码名（用于状态栏显示）
pub struct DecodedText {
    pub text: String,
    pub encoding: String,
}

/// 自动检测编码并解码（检测只用文件头样本，全文只解码一次）
pub fn detect_and_decode(bytes: &[u8]) -> DecodedText {
    let sample = &bytes[..bytes.len().min(SAMPLE_SIZE)];
    let (enc, name, skip_bom) = detect_encoding(sample);

    let data = if skip_bom > 0 { &bytes[skip_bom..] } else { bytes };
    let (cow, _, _) = enc.decode(data);

    DecodedText {
        text: cow.into_owned(),
        encoding: name.to_string(),
    }
}

/// 按指定编码名解码（供用户手动切换编码时使用）
pub fn decode_with_label(bytes: &[u8], label: &str) -> DecodedText {
    let (data, bom) = match bytes {
        b if b.starts_with(&[0xEF, 0xBB, 0xBF]) => (&b[3..], "UTF-8 (BOM)"),
        b if b.starts_with(&[0xFF, 0xFE]) => (&b[2..], "UTF-16 LE (BOM)"),
        b if b.starts_with(&[0xFE, 0xFF]) => (&b[2..], "UTF-16 BE (BOM)"),
        _ => (bytes, ""),
    };

    let normalized = label.to_ascii_lowercase().replace(['_', ' '], "-");
    let enc = match normalized.as_str() {
        "utf-8" | "utf8" | "utf-8-bom" => UTF_8,
        "utf-16" | "utf-16le" | "utf-16-le" => UTF_16LE,
        "utf-16be" | "utf-16-be" => UTF_16BE,
        "gb18030" | "gbk" | "gb2312" => GB18030,
        "big5" => BIG5,
        "shift-jis" | "sjis" | "shift_jis" => SHIFT_JIS,
        "euc-jp" => EUC_JP,
        "euc-kr" => EUC_KR,
        _ => return detect_and_decode(bytes),
    };

    let (cow, _, _) = enc.decode(data);
    let name = if bom.is_empty() { label } else { bom };
    DecodedText {
        text: cow.into_owned(),
        encoding: name.to_string(),
    }
}

/// 仅根据文件头样本检测编码，返回 (编码, 名称, 需跳过的 BOM 字节数)
fn detect_encoding(sample: &[u8]) -> (&'static Encoding, &'static str, usize) {
    // ---- 1. BOM ----
    if sample.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return (UTF_8, "UTF-8 (BOM)", 3);
    }
    if sample.starts_with(&[0xFF, 0xFE]) {
        return (UTF_16LE, "UTF-16 LE (BOM)", 2);
    }
    if sample.starts_with(&[0xFE, 0xFF]) {
        return (UTF_16BE, "UTF-16 BE (BOM)", 2);
    }

    if sample.len() < 4 {
        return (UTF_8, "UTF-8", 0);
    }

    // ---- 2. 严格 UTF-8（容忍样本末尾被截断的多字节字符）----
    match std::str::from_utf8(sample) {
        Ok(_) => return (UTF_8, "UTF-8", 0),
        Err(e) => {
            // error_len() == None 表示"意外结尾"（序列不完整），
            // 且发生在样本末尾附近 → 是被采样截断，仍判为 UTF-8
            if e.error_len().is_none() && e.valid_up_to() >= sample.len().saturating_sub(3) {
                return (UTF_8, "UTF-8", 0);
            }
        }
    }

    // ---- 3. 无 BOM 的 UTF-16 ----
    if let Some((enc, name)) = detect_utf16_no_bom(sample) {
        return (enc, name, 0);
    }

    // ---- 4. 候选编码打分（只用样本，借用 str 不复制）----
    let candidates: &[(&Encoding, &'static str)] = &[
        (GB18030, "GB18030"),        // 覆盖 GBK / GB2312
        (BIG5, "Big5"),              // 繁体
        (SHIFT_JIS, "Shift-JIS"),    // 日文
        (EUC_JP, "EUC-JP"),
        (EUC_KR, "EUC-KR"),
    ];

    let mut best: Option<(f64, &'static Encoding, &'static str)> = None;
    for (enc, name) in candidates {
        // 不因 had_errors 硬性跳过：样本末尾可能截断一个多字节字符，
        // 正确的编码也会报少量错误。交给 quality_score 用替换字符惩罚来区分，
        // 错误编码会产生海量 U+FFFD，分数自然垫底。
        let (cow, _, _) = enc.decode(sample);
        let score = quality_score(&cow);
        if best.as_ref().map_or(true, |(s, _, _)| score > *s) {
            best = Some((score, enc, name));
        }
    }

    match best {
        Some((_, enc, name)) => (enc, name, 0),
        None => (UTF_8, "UTF-8 (容错)", 0),
    }
}

/// 通过空字节分布推断无 BOM 的 UTF-16 字节序
fn detect_utf16_no_bom(sample: &[u8]) -> Option<(&'static Encoding, &'static str)> {
    if sample.len() < 4 {
        return None;
    }

    let mut even_null = 0usize; // 偶数位为 0 → UTF-16 BE
    let mut odd_null = 0usize;  // 奇数位为 0 → UTF-16 LE
    for (i, &b) in sample.iter().enumerate() {
        if b == 0 {
            if i % 2 == 0 { even_null += 1; } else { odd_null += 1; }
        }
    }

    if odd_null > sample.len() / 4 && odd_null > even_null * 4 {
        return Some((UTF_16LE, "UTF-16 LE"));
    }
    if even_null > sample.len() / 4 && even_null > odd_null * 4 {
        return Some((UTF_16BE, "UTF-16 BE"));
    }
    None
}

/// 给解码结果打分：越像自然语言分数越高。
fn quality_score(s: &str) -> f64 {
    let mut score: i64 = 0;
    let mut count: i64 = 0;

    for c in s.chars() {
        count += 1;
        match c {
            '\u{FFFD}' => score -= 200, // 替换字符：严重惩罚
            '\u{0000}'..='\u{0008}' | '\u{000B}' | '\u{000C}' | '\u{000E}'..='\u{001F}' => {
                score -= 100 // 控制字符
            }
            '\n' | '\r' | '\t' => score += 1,
            c if c.is_ascii() => score += 2,
            c if ('\u{4E00}'..='\u{9FFF}').contains(&c) => score += 4, // CJK 汉字
            c if ('\u{3040}'..='\u{30FF}').contains(&c) => score += 10, // 日文假名：强信号
            c if ('\u{AC00}'..='\u{D7AF}').contains(&c) => score += 8, // 韩文
            c if ('\u{FF01}'..='\u{FF60}').contains(&c) => score += 3, // 全角标点
            _ => score -= 2,
        }
    }

    if count == 0 { 0.0 } else { score as f64 / count as f64 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Instant;

    #[test]
    fn test_detect_gb18030_chinese_novel() {
        let path = r"H:\Jpan\FICTION\空屋.txt";
        if !std::path::Path::new(path).exists() {
            eprintln!("测试文件不存在，跳过: {}", path);
            return;
        }
        let bytes = std::fs::read(path).unwrap();
        let result = detect_and_decode(&bytes);
        eprintln!("检测到编码: {}", result.encoding);
        eprintln!("内容前100字: {}", &result.text[..result.text.len().min(100)]);
        assert_eq!(result.encoding, "GB18030", "应检测为 GB18030");
        assert!(result.text.contains("空屋"), "应正确解码出中文");
        assert!(result.text.contains("福尔摩斯"), "应正确解码出中文");
    }

    #[test]
    fn test_utf8() {
        let bytes = "你好世界\nHello".as_bytes();
        let result = detect_and_decode(bytes);
        assert_eq!(result.encoding, "UTF-8");
        assert_eq!(result.text, "你好世界\nHello");
    }

    #[test]
    fn test_utf8_bom() {
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice("中文测试".as_bytes());
        let result = detect_and_decode(&bytes);
        assert_eq!(result.encoding, "UTF-8 (BOM)");
        assert_eq!(result.text, "中文测试");
    }

    /// 模拟大文件：验证采样检测后全文解码的速度
    #[test]
    fn test_benchmark_large_file() {
        let path = r"H:\Jpan\FICTION\空屋.txt";
        if !std::path::Path::new(path).exists() {
            eprintln!("测试文件不存在，跳过 benchmark");
            return;
        }
        let base = std::fs::read(path).unwrap();
        // 重复拼接成约 6MB 的大文件
        let mut big = Vec::with_capacity(base.len() * 200);
        for _ in 0..200 {
            big.extend_from_slice(&base);
        }
        eprintln!("测试文件大小: {:.2} MB", big.len() as f64 / 1024.0 / 1024.0);

        let t = Instant::now();
        let result = detect_and_decode(&big);
        let elapsed = t.elapsed();
        eprintln!("优化后解码耗时: {:?}", elapsed);
        eprintln!("检测编码: {}, 解码字符数: {}", result.encoding, result.text.chars().count());
        assert_eq!(result.encoding, "GB18030");
        // 6MB 文件解码应在 1 秒内完成
        assert!(elapsed.as_secs() < 1, "解码过慢: {:?}", elapsed);
    }
}
