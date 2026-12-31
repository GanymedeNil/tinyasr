//! Chinese inverse text normalization. Match specific expressions (clocks, fractions)
//! before general numbers. Leave ambiguous short runs and explicit names alone.
//! See the README for rule sources and examples.

use crate::Word;
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;

mod homophones;
mod pinyin;
use homophones::Hints;

/// Format spoken Chinese numbers, dates, clocks and fractions without loading a model.
///
/// ```
/// assert_eq!(tinyasr::normalize_zh("二〇二四年五月一日下午三点半"), "2024年5月1日下午3:30");
/// ```
pub fn normalize_zh(text: &str) -> String {
    normalize_zh_with_hotwords(text, &[])
}

/// As [`normalize_zh`], with contextual Mandarin pinyin matching for explicit hotwords.
///
/// ```
/// assert_eq!(tinyasr::normalize_zh_with_hotwords("请联系张伟老师", &["张炜"]), "请联系张炜老师");
/// ```
pub fn normalize_zh_with_hotwords(text: &str, phrases: &[&str]) -> String {
    let mut itn = ChineseItn::new();
    itn.protect(phrases);
    let mut out = String::new();
    let mut pos = 0;
    for (span, value) in itn.edits(text) {
        out.push_str(&text[pos..span.start]);
        out.push_str(&value);
        pos = span.end;
    }
    out.push_str(&text[pos..]);
    out
}

pub(crate) struct ChineseItn {
    pub enabled: bool,
    protected: Vec<String>,
    hints: Hints,
}

impl ChineseItn {
    pub fn new() -> Self {
        Self {
            enabled: true,
            protected: Vec::new(),
            hints: Hints::default(),
        }
    }

    pub fn protect(&mut self, phrases: &[&str]) {
        self.hints = Hints::from_phrases(phrases);
        self.protected = phrases
            .iter()
            .take(crate::context::MAX_HOTWORDS)
            .map(|s| s.trim())
            .filter(|s| s.chars().any(numeral))
            .map(String::from)
            .collect();
    }

    pub fn set_sources(&mut self, sources: &[(&str, f32)]) {
        self.protected.clear();
        self.hints = Hints::from_sources(sources);
    }

    // All spans refer to the original input. Do not re-normalize a restored name.
    fn edits(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut out = Vec::new();
        let mut start = 0;
        for (span, value) in self.hints.corrections(text) {
            number_edits(&text[start..span.start], start, &self.protected, &mut out);
            start = span.end;
            spelling_edits(text, span, value, &mut out);
        }
        number_edits(&text[start..], start, &self.protected, &mut out);
        out
    }

    /// Apply edits after timing. Keep the first join flag and the full interval of
    /// merged words. Work backwards so untouched offsets (including punctuation)
    /// stay valid even when the replacement changes the byte count.
    pub fn words(&self, lang: &str, mut words: Vec<Word>) -> Vec<Word> {
        if !self.enabled
            || !lang
                .split(['-', '_'])
                .next()
                .is_some_and(|l| l.eq_ignore_ascii_case("zh"))
        {
            return words;
        }
        let mut text = String::new();
        let mut starts = Vec::with_capacity(words.len());
        for w in &words {
            if !w.join && !text.is_empty() {
                text.push(' ');
            }
            starts.push(text.len());
            text.push_str(&w.text);
        }
        for (span, value) in self.edits(&text).into_iter().rev() {
            let first = starts.partition_point(|&p| p <= span.start) - 1;
            let last = starts.partition_point(|&p| p < span.end) - 1;
            let from = span.start - starts[first];
            let to = span.end - starts[last];
            if first == last {
                words[first].text.replace_range(from..to, &value);
            } else {
                let suffix = words[last].text.split_off(to);
                words[first].text.truncate(from);
                words[first].text.push_str(&value);
                words[first].text.push_str(&suffix);
                words[first].end = words[last].end;
                words.drain(first + 1..=last);
            }
        }
        words
    }
}

// Keep character timestamps for substitutions. When one written number maps
// to several sounds, merge only the changed middle of the word.
fn spelling_edits(text: &str, span: Range<usize>, value: String, out: &mut Vec<(Range<usize>, String)>) {
    let src = &text[span.clone()];
    // A space inserted for join=false belongs to neither timed word. Do not
    // trim the edit down to a byte range ending inside that virtual space.
    if src.contains(char::is_whitespace) {
        out.push((span, value));
        return;
    }
    if src.chars().count() == value.chars().count() {
        for ((i, c), d) in src.char_indices().zip(value.chars()) {
            if c != d {
                let pos = span.start + i;
                out.push((pos..pos + c.len_utf8(), d.to_string()));
            }
        }
        return;
    }
    let same = |(a, b): &(char, char)| a == b;
    let left: usize = src
        .chars()
        .zip(value.chars())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    let right: usize = src[left..]
        .chars()
        .rev()
        .zip(value[left..].chars().rev())
        .take_while(same)
        .map(|(c, _)| c.len_utf8())
        .sum();
    if left + right >= src.len().min(value.len()) {
        out.push((span, value));
    } else {
        out.push((
            span.start + left..span.end - right,
            value[left..value.len() - right].into(),
        ));
    }
}

fn digit(c: char) -> Option<u32> {
    Some(match c {
        '零' | '〇' | '○' => 0,
        '一' | '幺' => 1,
        '二' | '两' | '兩' => 2,
        '三' => 3,
        '四' => 4,
        '五' => 5,
        '六' => 6,
        '七' => 7,
        '八' => 8,
        '九' => 9,
        '０'..='９' => c as u32 - '０' as u32,
        _ => return c.to_digit(10),
    })
}

fn unit(c: char) -> Option<u64> {
    Some(match c {
        '十' => 10,
        '百' => 100,
        '千' => 1000,
        '万' | '萬' => 10_000,
        '亿' | '億' => 100_000_000,
        _ => return None,
    })
}

fn numeral(c: char) -> bool {
    digit(c).is_some() || unit(c).is_some()
}

fn prefix(s: &str, test: impl Fn(char) -> bool) -> &str {
    &s[..s.len() - s.trim_start_matches(test).len()]
}

/// Digit sequences (years, IDs, fractional parts) preserve leading and trailing zeroes.
fn digits(s: &str) -> Option<String> {
    s.chars().map(|c| char::from_digit(digit(c)?, 10)).collect()
}

/// Within each section the multipliers must decrease. An omitted lower
/// place in 一百二 means 120, while the explicit zero in 一百零二 means 102.
fn integer(s: &str) -> Option<String> {
    if s.is_empty() {
        return None;
    }
    if !s.chars().any(|c| unit(c).is_some()) {
        return digits(s);
    }
    let (mut total, mut section, mut pending) = (0u64, 0u64, 0u64);
    let (mut large, mut small) = (u64::MAX, 10_000);
    let mut zero = false;
    for c in s.chars() {
        if let Some(d) = digit(c) {
            if pending == 0 && d == 0 {
                zero = true;
            }
            // Avoid reading a range like 两三百 as 2300.
            if pending != 0 && !c.is_ascii_digit() && !('０'..='９').contains(&c) {
                return None;
            }
            pending = pending.checked_mul(10)?.checked_add(d as u64)?;
            continue;
        }
        let scale = unit(c)?;
        if scale < 10_000 {
            if scale >= small {
                return None;
            }
            if pending == 0 {
                if scale != 10 {
                    return None;
                }
                pending = 1;
            }
            section = section.checked_add(pending.checked_mul(scale)?)?;
            small = scale;
        } else {
            if scale >= large || section == 0 && pending == 0 {
                return None;
            }
            total = total.checked_add(section.checked_add(pending)?.checked_mul(scale)?)?;
            large = scale;
            section = 0;
            small = 10_000;
        }
        pending = 0;
        zero = false;
    }
    if pending != 0 && pending < 10 && !zero {
        let place = if small < 10_000 { small } else { large };
        pending = pending.checked_mul(place / 10)?;
    }
    Some(total.checked_add(section)?.checked_add(pending)?.to_string())
}

/// Keep a final 万/亿 as a readable quantity. Parse compound forms like 一万零三 in full.
fn scalar(s: &str) -> Option<(usize, String)> {
    let raw = prefix(s, numeral);
    let mut n = raw.len();
    let mut value = if let Some(base) = raw
        .strip_suffix(['万', '萬', '亿', '億'])
        .filter(|b| !b.contains(['万', '萬', '亿', '億']))
    {
        let mut v = integer(base)?;
        v.push_str(&raw[base.len()..]);
        v
    } else {
        integer(raw)?
    };
    if let Some(rest) = s[n..].strip_prefix(['点', '點', '.', '．']) {
        let fraction = prefix(rest, |c| digit(c).is_some());
        if !fraction.is_empty() {
            n = s.len() - rest.len() + fraction.len();
            value.push('.');
            value.push_str(&digits(fraction)?);
        }
    }
    Some((n, value))
}

fn starts(s: &str, choices: &[&str]) -> bool {
    choices.iter().any(|p| s.starts_with(p))
}

fn clock(before: &str, s: &str, raw: &str) -> Option<(usize, String)> {
    let tail = &s[raw.len()..];
    let rest = tail.strip_prefix(['点', '點', '时', '時'])?;
    let hour = integer(raw)?.parse::<u32>().ok()?;
    if hour > 23 {
        return None;
    }
    let n = s.len() - rest.len();
    for (spoken, minutes) in [("半", 30), ("一刻", 15), ("三刻", 45), ("整", 0)] {
        if rest.starts_with(spoken) {
            return Some((n + spoken.len(), format!("{hour}:{minutes:02}")));
        }
    }
    let time_hint = ["凌晨", "早上", "上午", "中午", "下午", "傍晚", "晚上"]
        .iter()
        .any(|t| before.ends_with(t));
    let m = prefix(rest, numeral);
    if m.is_empty() {
        return (time_hint || rest.starts_with(['钟', '鐘'])).then(|| (raw.len(), hour.to_string()));
    }
    let after = &rest[m.len()..];
    if starts(after, &["分钟", "分鐘", "分之"]) {
        return None;
    }
    let minutes = integer(m)?.parse::<u32>().ok()?;
    // 三点一四 is a decimal. A time cue, a spoken tens place or 分 disambiguates.
    let explicit = after.starts_with('分');
    if minutes >= 60 || !(explicit || time_hint || m.contains('十') || tail.starts_with(['时', '時'])) {
        return None;
    }
    let mut used = n + m.len();
    let mut value = format!("{hour}:{minutes:02}");
    if explicit {
        used += '分'.len_utf8();
        let seconds = prefix(&s[used..], numeral);
        if let Some(sec) = integer(seconds)
            .and_then(|v| v.parse::<u32>().ok())
            .filter(|&v| v < 60 && s[used + seconds.len()..].starts_with('秒'))
        {
            used += seconds.len() + '秒'.len_utf8();
            value.push_str(&format!(":{sec:02}"));
        }
    }
    Some((used, value))
}

/// Specific forms take priority over general numbers. A single digit needs a
/// unit or another strong cue, so 一起, 一点也不 and 星期五 keep their spelling.
fn expression(before: &str, s: &str, raw: &str) -> Option<(usize, String)> {
    let tail = &s[raw.len()..];
    if tail.starts_with('度')
        && raw.chars().count() == 1
        && homophones::measurement(before)
        && let Some(scale) = unit(raw.chars().next()?)
    {
        return Some((raw.len(), scale.to_string()));
    }
    if let Some(rhs) = tail.strip_prefix("分之") {
        let unsigned = rhs.strip_prefix(['负', '負']).unwrap_or(rhs);
        let sign = if rhs == unsigned { "" } else { "-" };
        let (n, num) = if raw == "百" && unsigned.starts_with('百') {
            ('百'.len_utf8(), String::from("100"))
        } else {
            scalar(unsigned)?
        };
        let value = match raw {
            "百" => format!("{sign}{num}%"),
            "千" => format!("{sign}{num}‰"),
            _ => {
                let denominator = integer(raw)?;
                if denominator.bytes().all(|c| c == b'0') {
                    return None;
                }
                format!("{sign}{num}/{denominator}")
            }
        };
        return Some((s.len() - unsigned.len() + n, value));
    }
    if let Some(t) = clock(before, s, raw) {
        return Some(t);
    }
    let (n, value) = scalar(s)?;
    let count = raw.chars().count();
    let date =
        tail.starts_with('年') || raw.starts_with(['零', '〇', '0']) && tail.starts_with(['月', '日', '号', '號']);
    let measured = tail.starts_with([
        '年', '月', '日', '号', '號', '元', '块', '塊', '岁', '歲', '米', '克', '斤', '吨', '噸', '秒', '折', '倍',
        '层', '層',
    ]) || starts(
        tail,
        &[
            "公里",
            "公斤",
            "小时",
            "小時",
            "分钟",
            "分鐘",
            "毫升",
            "公分",
            "摄氏度",
            "攝氏度",
        ],
    );
    let signed = before.ends_with(['负', '負']);
    let scaled = raw.chars().any(|c| unit(c).is_some());
    let full_width = raw.chars().all(|c| ('０'..='９').contains(&c));
    if count == 1 && n == raw.len() && !measured && !signed && !full_width {
        return None;
    }
    if !scaled && count == 2 && !date && !full_width && n == raw.len() {
        return None;
    }
    if !scaled && count > 1 && raw.contains(['两', '兩']) {
        return None;
    }
    if scaled
        && (tail.starts_with(['几', '幾'])
            || raw == "十" && tail.starts_with('分') && !tail.starts_with("分钟") && !tail.starts_with("分鐘"))
    {
        return None;
    }
    Some((n, value))
}

fn number_edits(text: &str, offset: usize, protected: &[String], out: &mut Vec<(Range<usize>, String)>) {
    if text.is_empty() {
        return;
    }
    // Reserve names before parsing, even if a number starts just before a
    // protected term. Never consume the 一 of 一起 as a preceding number's units.
    let mut keep = Vec::new();
    for phrase in protected
        .iter()
        .map(String::as_str)
        .chain(["一起", "一共", "一样", "一樣", "一直"])
    {
        keep.extend(text.match_indices(phrase).filter_map(|(i, p)| {
            let end = i + p.len();
            // A hotword starting with a place value can overlap a measured quantity.
            let scale_in_quantity = p.starts_with(|c| unit(c).is_some())
                && (text[..i].ends_with(numeral) || p.ends_with('度') && homophones::measurement(&text[..i]));
            if scale_in_quantity || p.chars().all(numeral) && text[end..].starts_with('度') {
                None
            } else {
                Some(i..end)
            }
        }));
    }
    keep.sort_unstable_by_key(|r| r.start);
    let mut start = 0;
    for span in keep {
        if start < span.start {
            scan(&text[start..span.start], offset + start, out);
        }
        start = start.max(span.end);
    }
    scan(&text[start..], offset + start, out);
}

fn scan(text: &str, offset: usize, out: &mut Vec<(Range<usize>, String)>) {
    let mut i = 0;
    while i < text.len() {
        let s = &text[i..];
        let c = s.chars().next().unwrap();
        if !numeral(c) && !matches!(c, '负' | '負') {
            i += c.len_utf8();
            continue;
        }
        if let Some(p) = [
            "一千零一夜",
            "一五一十",
            "十二生肖",
            "十全十美",
            "三三两两",
            "三三兩兩",
            "三心二意",
            "十字",
            "十一假期",
        ]
        .iter()
        .find(|p| s.starts_with(**p))
        {
            i += p.len();
            continue;
        }
        let before = &text[..i];
        if before.ends_with("星期")
            || before.ends_with(['周', '週'])
            || before.ends_with("礼拜")
            || before.ends_with("禮拜")
        {
            i += c.len_utf8();
            continue;
        }
        let body = s.strip_prefix(['负', '負']).unwrap_or(s);
        let raw = prefix(body, numeral);
        if raw.is_empty() {
            i += c.len_utf8();
            continue;
        }
        let sign = s.len() - body.len();
        if let Some((n, mut value)) = expression(&text[..i + sign], body, raw) {
            let end = i + sign + n;
            if sign > 0 {
                value.insert(0, '-');
            }
            if value != text[i..end] {
                out.push((offset + i..offset + end, value));
            }
            i = end;
        } else {
            i += sign + raw.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cases(pairs: &[(&str, &str)]) {
        for &(input, expected) in pairs {
            assert_eq!(normalize_zh(input), expected, "{input}");
            assert_eq!(normalize_zh(expected), expected, "repeat: {expected}");
        }
    }

    #[test]
    fn dates_and_serials() {
        cases(&[
            ("二〇二四年十二月三十一日", "2024年12月31日"),
            ("一九九八年五月二十号", "1998年5月20号"),
            ("两千零二十四年，一共二十年", "2024年，一共20年"),
            ("二零2四年六月八號", "2024年6月8號"),
            ("零八年，九八年", "08年，98年"),
            ("电话是幺三八零零幺三八零零零", "电话是13800138000"),
            ("编号零零七，二〇二五版", "编号007，2025版"),
            ("２０２４年３月１日", "2024年3月1日"),
            ("二零二五年零五月零六号", "2025年05月06号"),
            ("三万一起算", "3万一起算"),
        ]);
    }

    #[test]
    fn amounts_and_fractions() {
        cases(&[
            ("一百零二元，一百二元，一万二千三百四十五元", "102元，120元，12345元"),
            ("两千五百万元，三点零五亿元", "2500万元，3.05亿元"),
            ("一亿零三万零五元", "100030005元"),
            ("三分之一、十二分之七、负四分之三", "1/3、7/12、-3/4"),
            ("增長百分之十二點五，佔千分之二", "增長12.5%，佔2‰"),
            ("百分之负零点五，负百分之三，百分之百", "-0.5%，-3%，100%"),
            ("零下三点五度，负二点零三米", "零下3.5度，-2.03米"),
            ("预计3.5万元，实收1234万元。", "预计3.5万元，实收1234万元。"),
        ]);
    }

    #[test]
    fn time_or_decimal() {
        cases(&[
            ("下午三点半，早上八点零五分", "下午3:30，早上8:05"),
            ("七時三十分二十秒，兩點一刻", "7:30:20，2:15"),
            ("晚上九点零五，三点一四", "晚上9:05，3.14"),
            ("星期三下午二点五十分", "星期三下午2:50"),
            ("2024年5月20号下午3点半", "2024年5月20号下午3:30"),
            ("这次用时三点五分钟", "这次用时3.5分钟"),
        ]);
    }

    #[test]
    fn ambiguous_text_is_preserved() {
        for s in [
            "我们一起走，一点也不难，一个都不少。",
            "统一、唯一、第一、星期五、周一、五一、十一假期",
            "一千零一夜，十分高兴，一心一意，十全十美。",
            "百度和通义千问，三三两两，千万别迟到",
            "两三年，七八十人，十几公里",
            "今天3:30见，增长12.50%，编号0013。",
            "大陆年度报告",
            "",
            "99999999999999999999999999999万亿",
            "😀hello",
        ] {
            assert_eq!(normalize_zh(s), s);
        }
    }

    #[test]
    fn word_boundaries_timestamps_and_hotwords() {
        let mut itn = ChineseItn::new();
        let words = ["在", "二", "零", "二", "四", "年，", "三", "点", "半。"]
            .iter()
            .enumerate()
            .map(|(i, &text)| Word {
                text: text.into(),
                start: i as f32,
                end: (i + 1) as f32,
                join: i > 0,
            })
            .collect::<Vec<_>>();
        assert_eq!(itn.words("ja", words.clone()), words);
        let formatted = itn.words("zh-Hans", words.clone());
        assert_eq!(formatted.len(), 4);
        assert_eq!(
            formatted[1],
            Word {
                text: "2024".into(),
                start: 1.0,
                end: 5.0,
                join: true
            }
        );
        assert_eq!(formatted[2], words[5]);
        assert_eq!(
            formatted[3],
            Word {
                text: "3:30。".into(),
                start: 6.0,
                end: 9.0,
                join: true
            }
        );
        itn.protect(&["二零二四", "三点半"]);
        assert_eq!(itn.words("zh-Hant", words.clone()), words);
        itn.protect(&[]);
        assert_eq!(itn.words("zh", words.clone()), formatted);
        itn.enabled = false;
        assert_eq!(itn.words("zh", words.clone()), words);
    }
}
