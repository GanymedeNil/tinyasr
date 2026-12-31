//! Contextual hotword matching, before number formatting. Candidates come only
//! from the caller. All spans index the original UTF-8, never the pinyin string.
use super::pinyin::{Reading, Sound, Syllable, decimal, tokenize};
use super::{numeral, starts, unit};
use crate::context::MAX_HOTWORDS;
use alloc::string::String;
use alloc::vec::Vec;
use core::cmp::Reverse;
use core::ops::Range;

#[derive(Default)]
pub(super) struct Hints {
    terms: Vec<Term>,
}

struct Term {
    spelling: String,
    sounds: Vec<Sound>,
}

struct Hit<'a> {
    span: Range<usize>,
    target: &'a str,
    // Phonetic similarity, literal agreement and local mention break ties.
    rank: (u16, usize, bool),
    exact: bool,
    needs_context: bool,
    anchor: bool,
}

impl Hints {
    pub fn from_phrases(phrases: &[&str]) -> Self {
        let mut hints = Self::default();
        for name in phrases.iter().take(MAX_HOTWORDS) {
            hints.add(name.trim());
        }
        hints
    }

    pub fn from_sources(sources: &[(&str, f32)]) -> Self {
        let mut hints = Self::default();
        for &(s, weight) in sources {
            if !weight.is_finite() || weight <= 0.0 {
                continue;
            }
            for phrase in s.split(|c: char| !c.is_alphanumeric()).filter(|s| !s.is_empty()) {
                // A title can contain a product name immediately before its category.
                if let Some(n) = CATEGORIES
                    .iter()
                    .filter_map(|p| phrase.find(p))
                    .filter(|&n| n > 0)
                    .min()
                {
                    hints.add(&phrase[..n]);
                }
                hints.add(phrase);
                if hints.terms.len() == MAX_HOTWORDS {
                    return hints;
                }
            }
        }
        hints
    }

    fn add(&mut self, name: &str) {
        if self.terms.len() >= MAX_HOTWORDS
            || !(2..=24).contains(&name.chars().count())
            || !name.chars().any(crate::context::is_han)
            || !name.chars().all(char::is_alphanumeric)
            || self.terms.iter().any(|t| t.spelling == name)
        {
            return;
        }
        self.terms.push(Term {
            spelling: name.into(),
            sounds: name.chars().map(Sound::new).collect(),
        });
    }

    pub fn corrections(&self, text: &str) -> Vec<(Range<usize>, String)> {
        if self.terms.is_empty() || text.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        let mut reserved = Vec::new();
        for t in &self.terms {
            for (i, word) in text.match_indices(&t.spelling) {
                reserved.push(i..i + word.len());
            }
        }
        let has_number = text.contains(decimal);
        for reading in [Reading::Digits, Reading::Cardinal, Reading::Short] {
            if reading != Reading::Digits && !has_number {
                break;
            }
            let input = tokenize(text, reading);
            for t in &self.terms {
                let n = t.sounds.len();
                for (i, window) in input.windows(n).enumerate() {
                    // A written number expands to several sounds on one span.
                    if i > 0 && input[i - 1].span == window[0].span
                        || input.get(i + n).is_some_and(|s| s.span == window[n - 1].span)
                    {
                        continue;
                    }
                    if let Some(hit) = t.compare(text, window, &reserved) {
                        hits.push(hit);
                    }
                }
            }
        }
        // Compare alternative readings and spellings on the same span first.
        // A tie between distinct names is ambiguous regardless of list order.
        hits.sort_unstable_by_key(|h| (h.span.start, h.span.end, Reverse(h.rank)));
        let mut chosen = Vec::new();
        for group in hits.chunk_by(|a, b| a.span == b.span) {
            let first = &group[0];
            if !group.iter().any(|h| h.rank == first.rank && h.target != first.target) {
                chosen.push(first);
            }
        }
        // A neighbouring name separated by a conjunction is independent evidence.
        let mut supported = vec![false; chosen.len()];
        for (i, h) in chosen.iter().enumerate() {
            let Some(link) = text[h.span.end..].chars().next() else {
                continue;
            };
            if !matches!(link, '和' | '合' | '与' | '與' | '跟' | '、') {
                continue;
            }
            let start = h.span.end + link.len_utf8();
            let j = chosen.partition_point(|other| other.span.start < start);
            for (k, other) in chosen[j..].iter().take_while(|p| p.span.start == start).enumerate() {
                if (h.anchor || other.anchor) && h.target != other.target {
                    supported[i] = true;
                    supported[j + k] = true;
                }
            }
        }
        let mut chosen: Vec<_> = chosen
            .into_iter()
            .zip(supported)
            .filter_map(|(h, pair)| (!h.needs_context || pair).then_some(h))
            .collect();
        // compare() has already ruled out changing any exact terms. A longer
        // match may still fix a prefix while keeping an exact suffix.
        chosen.sort_unstable_by_key(|h| (h.exact, Reverse((h.rank.0, h.span.len(), h.rank.1)), h.span.start));
        let mut accepted: Vec<&Hit> = Vec::new();
        let mut used = vec![false; text.len()];
        for h in chosen {
            if !used[h.span.clone()].contains(&true) {
                used[h.span.clone()].fill(true);
                accepted.push(h);
            }
        }
        accepted.sort_unstable_by_key(|h| h.span.start);
        let mut out = Vec::new();
        for (i, h) in accepted.iter().enumerate() {
            if i > 0 {
                let between = accepted[i - 1].span.end..h.span.start;
                if &text[between.clone()] == "合" && !reserved.iter().any(|r| overlaps(r, &between)) {
                    out.push((between, String::from("和")));
                }
            }
            if !h.exact {
                out.push((h.span.clone(), String::from(h.target)));
            }
        }
        out
    }
}

fn overlaps(a: &Range<usize>, b: &Range<usize>) -> bool {
    a.start < b.end && b.start < a.end
}

impl Term {
    fn compare<'a>(&'a self, text: &str, window: &[Syllable], reserved: &[Range<usize>]) -> Option<Hit<'a>> {
        let n = window.len();
        let mut cost = 0;
        let mut literal = 0;
        for (input, &sound) in window.iter().zip(&self.sounds) {
            cost += sound.cost(input.sound)?;
            literal += usize::from(text[input.span.clone()].starts_with(sound.ch));
        }
        // 85% average similarity, with at most one fuzzy syllable.
        if cost > 15 * n as u16 || cost >= 80 {
            return None;
        }
        let mut start = window[0].span.start;
        let end = window[n - 1].span.end;
        let after = &text[end..];
        let scale = |c| unit(c).is_some();
        if self.spelling.starts_with(scale) && text[start..].starts_with(scale) && text[..start].ends_with('一') {
            start -= '一'.len_utf8();
        }
        let before = &text[..start];
        let span = start..end;
        let actual = &text[span.clone()];
        let exact = actual == self.spelling;
        let ascii = |c: char| c.is_ascii_alphanumeric();
        if before.ends_with(ascii) && actual.starts_with(ascii) || after.starts_with(ascii) && actual.ends_with(ascii) {
            return None;
        }
        let numeric = actual.contains(decimal) || actual.starts_with(numeral) || self.spelling.chars().all(numeral);
        if numeric
            && actual.ends_with(numeral)
            && after.trim_start().starts_with([
                '元', '块', '塊', '角', '分', '度', '米', '年', '月', '日', '万', '萬', '亿', '億', '%', '％',
            ])
        {
            return None;
        }
        if numeric
            && (numeric_prefix(before.trim_end())
                || measurement(before.trim_end())
                || actual
                    .find(decimal)
                    .is_some_and(|i| measurement(actual[..i].trim_end()))
                || unit_suffix(after.trim_start())
                || actual.split_once('度').is_some_and(|(_, rest)| unit_suffix(rest)))
        {
            return None;
        }
        if !exact {
            // Exact terms may be part of a longer correction only if retained.
            for r in reserved.iter().filter(|r| overlaps(r, &span)) {
                if r.start < start || r.end > end || *r == span || !self.spelling.contains(&text[r.clone()]) {
                    return None;
                }
            }
        }
        let cue = name_context(before.trim_end(), after.trim_start());
        let anchored = literal >= 2 && !self.spelling.chars().all(numeral);
        let coordinated = starts(after, &["一起", "联合", "聯合", "共同", "分别", "分別"]);
        if numeric && cost >= 40 && !anchored && !coordinated {
            return None;
        }
        let needs_context = !exact && !cue && (n == 2 || numeric && !anchored || cost >= 40 || literal == 0 && n < 4);
        let local = |c: char| "。？！?!；;\n".contains(c);
        let left = before.char_indices().rev().nth(23).map_or(0, |(i, _)| i);
        let right = after.char_indices().nth(24).map_or(after.len(), |(i, _)| i);
        let seen = before[left..].rsplit(local).next()?.contains(&self.spelling)
            || after[..right].split(local).next()?.contains(&self.spelling);
        Some(Hit {
            span,
            target: &self.spelling,
            exact,
            rank: (1000 - cost * 10 / n as u16, literal, seen),
            needs_context,
            anchor: (!needs_context || coordinated || cost < 40 && !numeric) && !self.spelling.chars().all(numeral),
        })
    }
}

const CATEGORIES: &[&str] = &[
    "公司",
    "集团",
    "集團",
    "科技",
    "平台",
    "软件",
    "軟體",
    "系统",
    "系統",
    "应用",
    "應用",
    "助手",
    "地图",
    "地圖",
    "网盘",
    "網盤",
    "搜索",
    "搜尋",
    "浏览器",
    "瀏覽器",
    "百科",
    "论坛",
    "論壇",
    "项目",
    "項目",
    "团队",
    "團隊",
    "学校",
    "學校",
    "大学",
    "大學",
    "医院",
    "醫院",
    "银行",
    "銀行",
];

fn name_context(before: &str, after: &str) -> bool {
    ends(
        before,
        &[
            "联系",
            "聯繫",
            "联络",
            "聯絡",
            "邀请",
            "邀請",
            "欢迎",
            "歡迎",
            "通知",
            "叫",
            "名字是",
            "名叫",
            "我是",
            "请问",
            "請問",
            "请找",
            "請找",
            "转给",
            "轉給",
            "发给",
            "發給",
            "交给",
            "交給",
            "给",
            "給",
            "致电",
            "致電",
            "打开",
            "打開",
            "登录",
            "登錄",
            "登入",
            "访问",
            "訪問",
            "下载",
            "下載",
            "请用",
            "請用",
            "使用",
            "通过",
            "通過",
            "来自",
            "來自",
            "加入",
            "就职于",
            "就職於",
            "发到",
            "發到",
            "搜索",
            "搜尋",
            "名为",
            "名為",
        ],
    ) || starts(after, CATEGORIES)
        || starts(
            after,
            &[
                "老师",
                "老師",
                "先生",
                "女士",
                "教授",
                "医生",
                "醫生",
                "同学",
                "同學",
                "经理",
                "經理",
                "总监",
                "總監",
                "负责",
                "負責",
                "主持",
                "发言",
                "發言",
                "参加",
                "參加",
                "来了",
                "來了",
                "您好",
                "你好",
                "的电话",
                "的電話",
                "官网",
                "官網",
                "发布",
                "發佈",
                "推出",
                "的产品",
                "的產品",
                "是一家",
                "上查",
                "上搜",
                "搜",
                "查",
                "一下",
                "安全",
                "杀毒",
                "殺毒",
                "翻译",
                "翻譯",
                "文库",
                "文庫",
                "云盘",
                "雲盤",
            ],
        )
        || before.ends_with(['在', '去'])
            && starts(after, &["工作", "上班", "任职", "任職", "实习", "實習", "面试", "面試"])
}

fn ends(text: &str, cues: &[&str]) -> bool {
    cues.iter().any(|p| text.ends_with(p))
}

fn numeric_prefix(before: &str) -> bool {
    before.ends_with(['.', '．', '+', '-', '负', '負']) || before.ends_with(numeral)
}

pub(super) fn measurement(before: &str) -> bool {
    // Restrict the check to the nearest predicate, not the whole sentence.
    let stem = before.trim_end_matches(['是', '到', '为', '為', '有', '达', '達', '了', '至', '近', '约', '約']);
    ends(before, &["升到", "降到", "升至", "降至"])
        || ends(
            stem,
            &[
                "温度", "溫度", "水温", "水溫", "气温", "氣溫", "摄氏", "攝氏", "华氏", "華氏", "零下", "加热", "加熱",
                "烧", "燒", "沸点", "沸點", "高温", "高溫", "角度", "旋转", "旋轉", "转动", "轉動", "近视", "近視",
                "远视", "遠視", "散光", "用电", "用電", "耗电", "耗電",
            ],
        )
}

fn unit_suffix(after: &str) -> bool {
    starts(
        after,
        &[
            "电",
            "電",
            "角",
            "水",
            "开水",
            "開水",
            "高温",
            "高溫",
            "摄氏",
            "攝氏",
            "华氏",
            "華氏",
            "泡",
            "冲泡",
            "沖泡",
            "烘",
            "烤",
            "蒸",
            "煮",
            "消毒",
            "杀菌",
            "殺菌",
            "加热",
            "加熱",
            "洗",
            "沸腾",
            "沸騰",
            "以上",
            "以下",
            "左右",
            "以内",
            "以內",
            "近视",
            "近視",
            "散光",
            "镜片",
            "鏡片",
            "的水",
            "的开水",
            "的開水",
            "的温度",
            "的溫度",
            "的角",
            "的电",
            "的電",
            "的高温",
            "的高溫",
        ],
    )
}

#[cfg(test)]
mod tests {
    use super::super::ChineseItn;
    use crate::{Word, normalize_zh, normalize_zh_with_hotwords as correct};

    #[test]
    fn caller_selects_the_spelling() {
        let raw = "请联系张伟老师，再邀请林雨桐一起参加会议。";
        assert_eq!(correct(raw, &[]), raw);
        assert_eq!(
            correct(raw, &["张炜", "林语彤"]),
            "请联系张炜老师，再邀请林语彤一起参加会议。"
        );
        assert_eq!(
            correct(raw, &["章玮", "林羽童"]),
            "请联系章玮老师，再邀请林羽童一起参加会议。"
        );
        assert_eq!(correct("請聯繫張偉老師。", &["張煒"]), "請聯繫張煒老師。");
        assert_eq!(correct("请给苏小行打电话", &["苏筱杭"]), "请给苏筱杭打电话");
        assert_eq!(
            correct("欢迎元景智联合清河数码", &["元景智联", "青禾数码"]),
            "欢迎元景智联和青禾数码"
        );
        assert_eq!(correct("打开星辰助手", &["星宸助手"]), "打开星宸助手");
        assert_eq!(correct("请联系银行团队", &["银航团队"]), "请联系银航团队");
        assert_eq!(correct("我家门口有家银行", &["银航"]), "我家门口有家银行");
        assert_eq!(
            correct("请联系新程，明天再看星辰。", &["星宸"]),
            "请联系新程，明天再看星辰。"
        );
    }

    #[test]
    fn fuzzy_sounds_need_evidence() {
        for (source, dest) in [
            ("请联系蓝海之星", "请联系南海之星"), // n/l
            ("请联系林森雨", "请联系林申雨"),     // sh/s
            ("请联系陈心然", "请联系程欣然"),     // en/eng
        ] {
            let word = dest.strip_prefix("请联系").unwrap();
            assert_eq!(correct(source, &[word]), dest);
        }
        for input in [
            "蓝海之星。",
            "请联系蓝海之心。",
            "请联系东海之星。",
            "请联系蓝海，之星。",
        ] {
            assert_eq!(correct(input, &["南海之星"]), input);
        }
        assert_eq!(correct("请给李蓝打电话", &["李南"]), "请给李蓝打电话");
        assert_eq!(
            correct("ＡI助手，ai助手，爱助手", &["爱助手"]),
            "ＡI助手，ai助手，爱助手"
        );
        assert_eq!(correct("请打开AI住手", &["AI助手"]), "请打开AI助手");
    }

    #[test]
    fn collisions_are_order_independent_and_exact_terms_win() {
        for list in [["张伟", "张炜"], ["张炜", "张伟"]] {
            assert_eq!(correct("联系张玮", &list), "联系张玮");
            assert_eq!(correct("张炜在吗，联系张玮", &list), "张炜在吗，联系张炜");
            assert_eq!(correct("张炜在吗？联系张玮", &list), "张炜在吗？联系张玮");
            assert_eq!(correct("联系张伟和张炜", &list), "联系张伟和张炜");
        }
        assert_eq!(correct("请打开科大迅飞", &["科大", "科大讯飞"]), "请打开科大讯飞");
        assert_eq!(correct("请打开科大迅飞", &["迅飞", "科大讯飞"]), "请打开科大迅飞");
        assert_eq!(correct("请联系林雨桐", &["林语", "林语彤"]), "请联系林语彤");
        assert_eq!(correct("请联系林雨桐", &["林雨桐", "林语彤"]), "请联系林雨桐");
        assert_eq!(correct("请联系林雨桐", &["林语彤", "林语彤"]), "请联系林语彤");
    }

    #[test]
    fn never_split_numbers_or_latin_words() {
        let words = ["天宫一号", "星百云", "千渡", "AI助手", "三六零"];
        assert_eq!(
            correct("请打开1000渡地图，水温1000度", &words),
            "请打开千渡地图，水温1000度"
        );
        for s in [
            "天宫11号",
            "星1100云",
            "热水1000度",
            "V1000渡地图",
            "XAI住手",
            "360度旋转",
            "打开1000度电",
        ] {
            assert_eq!(correct(s, &words), s);
        }
        let list = vec!["无关"; 64];
        assert_eq!(
            correct("请联系张伟老师", &[&list[..], &["张炜"]].concat()),
            "请联系张伟老师"
        );
    }

    #[test]
    fn per_character_timing_and_raw_context() {
        let mut itn = ChineseItn::new();
        itn.set_sources(&[("张炜", 1.5), ("林语彤", 0.)]);
        let words: Vec<Word> = ["🙂请联系", "张", "伟", "老师，", "林雨桐。"]
            .into_iter()
            .enumerate()
            .map(|(i, s)| Word {
                text: s.into(),
                start: i as f32,
                end: (i + 1) as f32,
                join: i != 0,
            })
            .collect();
        let mut want = words.clone();
        want[2].text = "炜".into();
        assert_eq!(itn.words("zh-Hans", words.clone()), want);
        itn.set_sources(&[]);
        assert_eq!(itn.words("zh-Hans", words.clone()), words);
    }

    fn with_names(text: &str) -> String {
        correct(text, &["百度", "通义千问", "三六零", "云启科技", "腾讯"])
    }

    #[test]
    fn local_evidence_beats_a_sentence_wide_topic() {
        for (s, expected) in [
            (
                "请用100度搜索水温达到100度需要多长时间",
                "请用百度搜索水温达到100度需要多长时间",
            ),
            (
                "我在100度工作，请把资料发到100度网盘。",
                "我在百度工作，请把资料发到百度网盘。",
            ),
            ("打開１００度地圖，再用100 度搜尋。", "打開百度地圖，再用百度搜尋。"),
            (
                "在100度上查一下，水烧到一百度了吗？",
                "在百度上查一下，水烧到100度了吗？",
            ),
            (
                "100度和腾讯，腾讯与100度，100度合云启科技",
                "百度和腾讯，腾讯与百度，百度和云启科技",
            ),
            ("100度合通义千问一起参加。", "百度和通义千问一起参加。"),
            ("白度地图和摆渡搜索", "百度地图和百度搜索"),
            ("打开一百度地图，用水温一百度的水。", "打开百度地图，用水温100度的水。"),
            ("温度达到百度，旋转百度。", "温度达到100度，旋转100度。"),
            ("三六零安全卫士，旋转三六零度", "三六零安全卫士，旋转360度"),
        ] {
            assert_eq!(with_names(s), expected, "{s}");
            assert_eq!(with_names(expected), expected, "{s}");
        }
    }

    #[test]
    fn preserve_quantities_and_ambiguous_text_despite_hotwords() {
        for s in [
            "100度。",
            "100度、三六零。",
            "100度，地图显示。",
            "水温100度，百度搜索。",
            "100度电，100度角，100度的水，100度左右",
            "近视100度，散光100度。",
            "我用100度泡茶",
            "请用100度的开水",
            "水烧到100度一下就沸腾了",
            "这个月我用100度。",
            "烤箱升到100度，打开百度。",
            "100度。搜索水温。",
            "1100度地图，0.100度搜索，-100度搜索",
            "温度达到100度，摄氏100度，100°C",
            "360度旋转",
            "百度电商和百度的电话",
            "提升百度搜索排名",
            "百度合同1000万元。",
            "几百度，数百度",
            "渡口有摆渡车。",
        ] {
            assert_eq!(with_names(s), s);
        }
        assert_eq!(with_names("水温一百度，烤箱两百度。"), "水温100度，烤箱200度。");
    }

    #[test]
    fn evidence_from_sources_and_explicit_names_is_replaceable() {
        let mut itn = ChineseItn::new();
        let words = || {
            vec![Word {
                text: "打开100度，100度电。".into(),
                start: 0.,
                end: 1.,
                join: false,
            }]
        };
        let read = |itn: &ChineseItn| itn.words("zh-Hans", words())[0].text.clone();
        assert_eq!(read(&itn), "打开100度，100度电。");
        itn.set_sources(&[("水温一百度", 2.), ("百度", 0.)]);
        assert_eq!(read(&itn), "打开100度，100度电。");
        itn.set_sources(&[("百度地图使用指南", 2.)]);
        assert_eq!(read(&itn), "打开百度，100度电。");
        itn.protect(&[]);
        assert_eq!(read(&itn), "打开100度，100度电。");
        itn.protect(&["百度"]);
        assert_eq!(read(&itn), "打开百度，100度电。");
        assert_eq!(itn.words("ja", words()), words());
        itn.enabled = false;
        assert_eq!(itn.words("zh", words()), words());
    }

    #[test]
    fn only_restore_numeric_aliases_with_evidence() {
        assert_eq!(
            normalize_zh("100度地图，打开100度，通义1000问。"),
            "100度地图，打开100度，通义1000问。"
        );
        assert_eq!(
            with_names("通义1000问合100度地图，360安全卫士"),
            "通义千问和百度地图，三六零安全卫士"
        );
        assert_eq!(correct("星100云和100朵云", &["星百云"]), "星百云和100朵云");
        assert_eq!(
            correct("100度飞桨和天宫1号，1号开会", &["百度飞桨", "天宫一号"]),
            "百度飞桨和天宫一号，1号开会"
        );
        assert_eq!(
            with_names("100度合同1000万一起发布新产品"),
            "百度和通义千问一起发布新产品"
        );
        assert_eq!(
            correct("100度合同1000万一起发布新产品", &["百度"]),
            "100度合同1000万一起发布新产品"
        );
        assert_eq!(
            correct("100度合同1000萬一起發佈", &["百度", "通義千問"]),
            "百度和通義千問一起發佈"
        );
    }

    #[test]
    fn number_and_unit_in_separate_timed_words() {
        let mut itn = ChineseItn::new();
        itn.protect(&["千渡", "一百零一号店"]);
        for (first, second, expected) in [("1000", "渡地图。", "千渡地图。"), ("101", "号店。", "一百零一号店。")]
        {
            let words = ["请打开", first, second]
                .into_iter()
                .enumerate()
                .map(|(i, s)| Word {
                    text: s.into(),
                    start: i as f32,
                    end: (i + 1) as f32,
                    join: i == 1,
                })
                .collect();
            let result = itn.words("zh-Hans", words);
            assert_eq!(result.len(), 2);
            assert_eq!(
                result[1],
                Word {
                    text: expected.into(),
                    start: 1.,
                    end: 3.,
                    join: true
                }
            );
        }
    }

    #[test]
    fn changes_preserve_times_and_punctuation() {
        let mut itn = ChineseItn::new();
        itn.protect(&["百度", "通义千问"]);
        let words: Vec<Word> = ["打", "开", "100", "度", "地", "图，", "通", "义", "1000", "问。"]
            .into_iter()
            .enumerate()
            .map(|(i, s)| Word {
                text: s.into(),
                start: i as f32,
                end: (i + 1) as f32,
                join: i != 0,
            })
            .collect();
        let mut want = words.clone();
        want[2].text = "百".into();
        want[8].text = "千".into();
        assert_eq!(itn.words("zh-Hans", words), want);
    }
}
