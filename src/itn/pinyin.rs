//! Tone-free Mandarin readings. tools/make_pinyin.py documents the data format
//! and regenerates pinyin.bin from Unihan (see UNICODE-LICENSE.txt).
use super::{digit, prefix};
use alloc::vec::Vec;
use core::ops::Range;

const DATA: &[u8] = include_bytes!("pinyin.bin");
const FIRST: usize = 0x3400;
const END: usize = 0xa000;

fn get(i: usize) -> u16 {
    u16::from_le_bytes([DATA[2 * i], DATA[2 * i + 1]])
}

#[derive(Clone, Copy)]
pub(super) struct Sound {
    pub ch: char,
    code: u16,
}

impl Sound {
    pub fn new(c: char) -> Self {
        let ch = match c {
            '〇' | '○' => '零',
            '0'..='9' | '０'..='９' => {
                ['零', '一', '二', '三', '四', '五', '六', '七', '八', '九'][digit(c).unwrap() as usize]
            }
            c => c.to_ascii_lowercase(),
        };
        let n = ch as usize;
        let code = if (FIRST..END).contains(&n) { get(n - FIRST) } else { 0 };
        Self { ch, code }
    }

    fn readings(self) -> impl Iterator<Item = u16> {
        let index = (self.code & 0x7fff) as usize + END - FIRST;
        let multiple = self.code & 0x8000 != 0;
        let count = if multiple { get(index) } else { 1 };
        (0..count).map(move |i| {
            if multiple {
                get(index + 1 + i as usize)
            } else {
                self.code
            }
        })
    }

    // Cost per syllable on a 0..100 scale. The low nine bits identify a
    // pronunciation family. Only one initial OR final may differ.
    pub fn cost(self, other: Self) -> Option<u16> {
        if self.ch == other.ch {
            return Some(0);
        }
        if self.code == 0 || other.code == 0 {
            return None;
        }
        if self.code == other.code {
            return Some(0);
        }
        let mut best = None;
        for (i, a) in self.readings().enumerate() {
            for (j, b) in other.readings().enumerate() {
                let cost = match a ^ b {
                    0 => {
                        if i + j == 0 {
                            return Some(0);
                        } else {
                            4
                        }
                    }
                    0x200 | 0x400 | 0x800 => 40, // z/zh, c/ch, s/sh, n/l or front/back nasal
                    0x1000 => 60,                // an/en
                    _ => continue,
                };
                best = Some(best.map_or(cost, |n: u16| n.min(cost)));
            }
        }
        best
    }
}

#[derive(Clone)]
pub(super) struct Syllable {
    pub sound: Sound,
    pub span: Range<usize>,
}

// A digit sequence may be read digit-by-digit or by place value. Keep
// original byte spans for timestamps, and never match part of a digit run.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Reading {
    Digits,
    Cardinal,
    Short,
}

pub(super) fn decimal(c: char) -> bool {
    matches!(c, '0'..='9' | '０'..='９')
}

// Names containing a scale can lose the spoken 一, or acquire it when
// written as a number. Both readings compete on the same original span.
fn cardinal(raw: &str, reading: Reading, span: Range<usize>, out: &mut Vec<Syllable>) -> bool {
    let n = raw.chars().count();
    if !(2..=9).contains(&n) || raw.starts_with(['0', '０']) {
        return false;
    }
    let mut emit = |ch| {
        out.push(Syllable {
            sound: Sound::new(ch),
            span: span.clone(),
        })
    };
    let mut zero = false;
    let mut group = false;
    for (i, c) in raw.chars().enumerate() {
        let pos = n - i - 1;
        let value = digit(c).unwrap();
        if value == 0 {
            zero = true;
        } else {
            if zero {
                emit('零');
            }
            zero = false;
            group = true;
            if !(i == 0 && value == 1 && reading == Reading::Short) {
                emit(c);
            }
            if !pos.is_multiple_of(4) {
                emit([' ', '十', '百', '千'][pos % 4]);
            }
        }
        if pos > 0 && pos.is_multiple_of(4) && group {
            emit(if pos == 4 { '万' } else { '亿' });
            group = false;
        }
    }
    true
}

pub(super) fn tokenize(text: &str, reading: Reading) -> Vec<Syllable> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let s = &text[i..];
        let c = s.chars().next().unwrap();
        if decimal(c) {
            let raw = prefix(s, decimal);
            let end = i + raw.len();
            if reading == Reading::Digits || !cardinal(raw, reading, i..end, &mut out) {
                for d in raw.chars() {
                    out.push(Syllable {
                        sound: Sound::new(d),
                        span: i..end,
                    });
                }
            }
            i = end;
            // A tokenizer can leave a space between a number and its unit.
            i += prefix(&text[i..], |c| matches!(c, ' ' | '\t')).len();
        } else {
            let end = i + c.len_utf8();
            out.push(Syllable {
                sound: Sound::new(c),
                span: i..end,
            });
            i = end;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pronunciation_and_digit_boundaries() {
        for (a, b, want) in [
            ('晴', '青', Some(0)),
            ('行', '杭', Some(4)),
            ('長', '常', Some(4)),
            ('南', '蓝', Some(40)),
            ('陈', '程', Some(40)),
            ('曾', '增', Some(4)),
            ('苏', '书', Some(40)),
            ('女', '努', None),
            ('海', '山', None),
            ('A', '啊', None),
        ] {
            assert_eq!(Sound::new(a).cost(Sound::new(b)), want, "{a} {b}");
        }
        for (input, reading, expected) in [
            ("１２３", Reading::Digits, "一二三"),
            ("100", Reading::Short, "百"),
            ("1000", Reading::Cardinal, "一千"),
            ("1020", Reading::Cardinal, "一千零二十"),
            ("003", Reading::Cardinal, "零零三"),
            ("31005", Reading::Cardinal, "三万一千零五"),
        ] {
            let seq = tokenize(input, reading);
            assert_eq!(
                seq.iter().map(|s| s.sound.ch).collect::<alloc::string::String>(),
                expected
            );
            assert!(seq.iter().all(|s| &input[s.span.clone()] == input));
        }
    }
}
