//! `windres` tối thiểu: gắn biểu tượng, thông tin phiên bản và manifest vào tệp .exe.
//!
//! Bộ Rust GNU không kèm `windres`. Tệp này đọc đúng phần cú pháp .rc mà Tauri và kịch bản đóng
//! gói sinh ra (VERSIONINFO, ICON, RT_MANIFEST), rồi nhờ `cvtres.exe` có sẵn trong Windows đổi
//! sang tệp .o. Gặp cú pháp lạ thì dừng với lỗi chứ không lặng lẽ bỏ qua.

use std::path::{Path, PathBuf};
use std::process::{exit, Command};
use std::{env, fs, iter};

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(u32),
    Text(String),
    Word(String),
    Mark(char),
}

fn tokens(source: &str) -> Result<Vec<Token>, String> {
    let mut found = Vec::new();
    for line in source.lines().filter(|l| !l.trim_start().starts_with('#')) {
        let mut rest = line.trim_start();
        while let Some(first) = rest.chars().next() {
            let used = if first == '"' {
                let (text, used) = quoted(rest)?;
                found.push(Token::Text(text));
                used
            } else if first.is_ascii_alphanumeric() {
                let end = rest.find(|c: char| !c.is_ascii_alphanumeric()).unwrap_or(rest.len());
                let word = &rest[..end];
                let number = match word.strip_prefix("0x") {
                    Some(hex) => u32::from_str_radix(hex, 16).ok(),
                    None => word.parse().ok(),
                };
                found.push(number.map_or_else(|| Token::Word(word.to_uppercase()), Token::Number));
                end
            } else if "{},".contains(first) {
                found.push(Token::Mark(first));
                1
            } else {
                return Err(format!("ký tự lạ {first:?} trong dòng: {line}"));
            };
            rest = rest[used..].trim_start();
        }
    }
    Ok(found)
}

/// Chuỗi trong ngoặc kép ở đầu `s` và số byte đã đọc. `""` là một dấu ngoặc kép.
fn quoted(s: &str) -> Result<(String, usize), String> {
    let mut text = String::new();
    let mut chars = s.char_indices().skip(1).peekable();
    while let Some((i, c)) = chars.next() {
        match c {
            '"' if chars.peek().is_some_and(|(_, n)| *n == '"') => {
                chars.next();
                text.push('"');
            }
            '"' => return Ok((text, i + 1)),
            '\\' => match chars.next().map(|(_, n)| n) {
                Some('n') => text.push('\n'),
                Some('t') => text.push('\t'),
                Some('0') => text.push('\0'),
                Some(other @ ('\\' | '"')) => text.push(other),
                other => return Err(format!("dấu \\ đi với {other:?}")),
            },
            _ => text.push(c),
        }
    }
    Err(format!("chuỗi chưa đóng: {s}"))
}

struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn next(&mut self) -> Result<Token, String> {
        self.at += 1;
        self.tokens.get(self.at - 1).cloned().ok_or_else(|| "tệp .rc kết thúc giữa chừng".to_string())
    }
    fn skip(&mut self, mark: char) -> bool {
        let hit = self.peek() == Some(&Token::Mark(mark));
        self.at += usize::from(hit);
        hit
    }
    fn expect(&mut self, mark: char) -> Result<(), String> {
        if self.skip(mark) { Ok(()) } else { Err(format!("thiếu {mark:?}, gặp {:?}", self.peek())) }
    }
    fn number(&mut self) -> Result<u32, String> {
        match self.next()? {
            Token::Number(n) => Ok(n),
            other => Err(format!("cần một số, gặp {other:?}")),
        }
    }
    fn text(&mut self) -> Result<String, String> {
        match self.next()? {
            Token::Text(t) => Ok(t),
            other => Err(format!("cần một chuỗi, gặp {other:?}")),
        }
    }
}

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RT_VERSION: u16 = 16;
const RT_MANIFEST: u16 = 24;

fn utf16z(s: &str) -> Vec<u8> {
    s.encode_utf16().chain(iter::once(0)).flat_map(u16::to_le_bytes).collect()
}

fn pad4(out: &mut Vec<u8>) {
    out.resize(out.len().next_multiple_of(4), 0);
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(32u32.to_le_bytes());
    for value in [0xFFFF, kind, 0xFFFF, id] {
        out.extend(value.to_le_bytes());
    }
    out.extend(0u32.to_le_bytes());
    // Cờ bộ nhớ (0x1030) và ngôn ngữ (0x0409): Windows ngày nay không dùng, nhưng khuôn tệp cần có.
    for value in [0x1030u16, 0x0409] {
        out.extend(value.to_le_bytes());
    }
    out.extend([0; 8]);
    out.extend(data);
    pad4(out);
}

fn icon(out: &mut Vec<u8>, id: u16, path: &str) -> Result<(), String> {
    let file = fs::read(path).map_err(|e| format!("không đọc được {path}: {e}"))?;
    let broken = || format!("{path} không phải tệp .ico hợp lệ");
    if file.get(..4) != Some([0, 0, 1, 0].as_slice()) {
        return Err(broken());
    }
    let count = file.get(4..6).map(|b| u16::from_le_bytes([b[0], b[1]])).ok_or_else(broken)?;
    let mut group = file[..6].to_vec();
    for i in 0..usize::from(count) {
        let entry = file.get(6 + i * 16..22 + i * 16).ok_or_else(broken)?;
        let field = |at: usize| u32::from_le_bytes(entry[at..at + 4].try_into().unwrap()) as usize;
        let image = file.get(field(12)..field(12) + field(8)).ok_or_else(broken)?;
        let image_id = i as u16 + 1;
        resource(out, RT_ICON, image_id, image);
        group.extend(&entry[..12]);
        group.extend(image_id.to_le_bytes());
    }
    resource(out, RT_GROUP_ICON, id, &group);
    Ok(())
}

/// Một nút của cây VERSIONINFO: độ dài, độ dài giá trị, kiểu (1 là chữ), tên, giá trị, nút con.
fn version_node(name: &str, value: &[u8], value_len: usize, is_text: bool, children: &[Vec<u8>]) -> Vec<u8> {
    let mut node = vec![0, 0];
    node.extend((value_len as u16).to_le_bytes());
    node.extend(u16::from(is_text).to_le_bytes());
    node.extend(utf16z(name));
    pad4(&mut node);
    node.extend(value);
    for child in children {
        pad4(&mut node);
        node.extend(child);
    }
    let len = (node.len() as u16).to_le_bytes();
    node[..2].copy_from_slice(&len);
    node
}

fn version_children(r: &mut Reader) -> Result<Vec<Vec<u8>>, String> {
    r.expect('{')?;
    let mut nodes = Vec::new();
    while !r.skip('}') {
        let word = r.next()?;
        let name = r.text()?;
        if word == Token::Word("BLOCK".into()) {
            nodes.push(version_node(&name, &[], 0, true, &version_children(r)?));
        } else if word == Token::Word("VALUE".into()) {
            r.expect(',')?;
            if let Some(Token::Text(_)) = r.peek() {
                let value = utf16z(&r.text()?);
                nodes.push(version_node(&name, &value, value.len() / 2, true, &[]));
            } else {
                let mut value = (r.number()? as u16).to_le_bytes().to_vec();
                while r.skip(',') {
                    value.extend((r.number()? as u16).to_le_bytes());
                }
                nodes.push(version_node(&name, &value, value.len(), false, &[]));
            }
        } else {
            return Err(format!("VERSIONINFO có mục lạ {word:?}"));
        }
    }
    Ok(nodes)
}

fn version_info(r: &mut Reader) -> Result<Vec<u8>, String> {
    let (mut file, mut product) = ([0u32; 4], [0u32; 4]);
    let (mut mask, mut flags, mut os, mut kind, mut subtype) = (0, 0, 0, 0, 0);
    while let Some(Token::Word(word)) = r.peek().cloned() {
        r.at += 1;
        match word.as_str() {
            "FILEVERSION" | "PRODUCTVERSION" => {
                let mut parts = [0; 4];
                for (i, part) in parts.iter_mut().enumerate() {
                    if i > 0 {
                        r.expect(',')?;
                    }
                    *part = r.number()?;
                }
                *(if word == "FILEVERSION" { &mut file } else { &mut product }) = parts;
            }
            "FILEOS" => os = r.number()?,
            "FILETYPE" => kind = r.number()?,
            "FILESUBTYPE" => subtype = r.number()?,
            "FILEFLAGSMASK" => mask = r.number()?,
            "FILEFLAGS" => flags = r.number()?,
            other => return Err(format!("VERSIONINFO có trường lạ {other}")),
        }
    }
    let [a, b, c, d] = file;
    let [e, f, g, h] = product;
    let fixed: Vec<u8> = [
        0xFEEF_04BD, 0x0001_0000, a << 16 | b, c << 16 | d, e << 16 | f, g << 16 | h, mask, flags, os,
        kind, subtype, 0, 0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    Ok(version_node("VS_VERSION_INFO", &fixed, fixed.len(), false, &version_children(r)?))
}

/// Đổi mã .rc sang nội dung tệp .res.
fn compile(source: &str) -> Result<Vec<u8>, String> {
    let mut r = Reader { tokens: tokens(source.trim_start_matches('\u{feff}'))?, at: 0 };
    let mut out = Vec::new();
    out.extend([0, 0, 0, 0, 32, 0, 0, 0, 0xFF, 0xFF, 0, 0, 0xFF, 0xFF, 0, 0]);
    out.extend([0; 16]);
    while r.peek().is_some() {
        let id = r.number()? as u16;
        match r.next()? {
            Token::Word(w) if w == "ICON" => {
                let path = r.text()?;
                icon(&mut out, id, &path)?;
            }
            Token::Word(w) if w == "VERSIONINFO" => {
                let data = version_info(&mut r)?;
                resource(&mut out, RT_VERSION, id, &data);
            }
            Token::Number(n) if n == u32::from(RT_MANIFEST) => {
                r.expect('{')?;
                let mut manifest = String::new();
                while !r.skip('}') {
                    manifest.push_str(&r.text()?);
                }
                resource(&mut out, RT_MANIFEST, id, manifest.trim().as_bytes());
            }
            other => return Err(format!("chưa hỗ trợ loại tài nguyên {other:?}")),
        }
    }
    Ok(out)
}

fn arguments() -> Result<(PathBuf, PathBuf), String> {
    let (mut input, mut output) = (None, None);
    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-i" | "--input" => input = args.next(),
            "-o" | "--output" => output = args.next(),
            "-I" | "--include-dir" | "-D" | "--define" | "-J" | "-O" | "-F" | "--target" | "-c" | "--codepage" => {
                args.next();
            }
            a if a.starts_with("--input=") => input = Some(a["--input=".len()..].to_string()),
            a if a.starts_with("--output=") => output = Some(a["--output=".len()..].to_string()),
            a if a.starts_with("-o") => output = Some(a[2..].to_string()),
            a if a.starts_with('-') => {}
            a if input.is_none() => input = Some(a.to_string()),
            a if output.is_none() => output = Some(a.to_string()),
            a => return Err(format!("tham số lạ {a}")),
        }
    }
    let input = input.ok_or("thiếu tệp .rc")?;
    let output = output.ok_or("thiếu tệp .o đầu ra")?;
    Ok((input.into(), output.into()))
}

fn run() -> Result<(), String> {
    if env::args().any(|a| a == "-V" || a == "--version") {
        println!("GNU windres (bản tối thiểu của SysSweep)");
        return Ok(());
    }
    let (input, output) = arguments()?;
    let source = fs::read_to_string(&input).map_err(|e| format!("không đọc được {}: {e}", input.display()))?;
    let res = output.with_extension("syssweep.res");
    fs::write(&res, compile(&source)?).map_err(|e| format!("không ghi được {}: {e}", res.display()))?;
    let windows = env::var("SystemRoot").map_err(|_| "không thấy thư mục Windows")?;
    let cvtres = Path::new(&windows).join(r"Microsoft.NET\Framework64\v4.0.30319\cvtres.exe");
    let done = Command::new(&cvtres)
        .args(["/NOLOGO", "/MACHINE:X64"])
        .arg(format!("/OUT:{}", output.display()))
        .arg(&res)
        .output()
        .map_err(|e| format!("không chạy được {}: {e}", cvtres.display()))?;
    let _ = fs::remove_file(&res);
    if done.status.success() {
        Ok(())
    } else {
        Err(format!("cvtres: {}{}", String::from_utf8_lossy(&done.stdout), String::from_utf8_lossy(&done.stderr)))
    }
}

fn main() {
    if let Err(e) = run() {
        eprintln!("windres: {e}");
        exit(1);
    }
}
