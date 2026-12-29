//! The language of the panel and the log: Turkish, or English if chosen.

use std::sync::atomic::{AtomicBool, Ordering};

static ENGLISH: AtomicBool = AtomicBool::new(false);

pub fn set_english(on: bool) {
    ENGLISH.store(on, Ordering::Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Ordering::Relaxed)
}

pub fn tr(turkish: &'static str, english_text: &'static str) -> &'static str {
    if english() {
        english_text
    } else {
        turkish
    }
}

/// `format!` in the chosen language.
#[macro_export]
macro_rules! text {
    ($turkish:literal, $english:literal) => {
        if $crate::lang::english() {
            format!($english)
        } else {
            format!($turkish)
        }
    };
}

/// `log!` in the chosen language.
#[macro_export]
macro_rules! say {
    ($turkish:literal, $english:literal) => {
        if $crate::lang::english() {
            $crate::log!($english)
        } else {
            $crate::log!($turkish)
        }
    };
}
