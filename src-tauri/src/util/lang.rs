//! Ngôn ngữ của chữ gửi lên giao diện. Giao diện báo ngôn ngữ một lần lúc mở, trước mọi lệnh khác.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_language(code: &str) -> Result<(), String> {
    let english = match code {
        "vi" => false,
        "en" => true,
        _ => return Err(format!("Unknown language: {code}")),
    };
    ENGLISH.store(english, Ordering::Relaxed);
    Ok(())
}

pub fn is_english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

/// `tr!("Đã dừng {name}", "Stopped {name}")`: như `format!`, chọn câu theo ngôn ngữ đang dùng.
#[macro_export]
macro_rules! tr {
    ($vi:literal, $en:literal $(, $arg:expr)* $(,)?) => {
        if $crate::util::lang::is_english() {
            format!($en $(, $arg)*)
        } else {
            format!($vi $(, $arg)*)
        }
    };
}

/// Như `tr!` nhưng trả `&'static str`, cho câu không có tham số.
#[macro_export]
macro_rules! trs {
    ($vi:literal, $en:literal $(,)?) => {
        if $crate::util::lang::is_english() { $en } else { $vi }
    };
}
