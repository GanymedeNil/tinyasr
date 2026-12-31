//! Resolve numeric spellings of names before ITN. Look at the immediate neighbours
//! of each occurrence, so a question about a temperature can also mention a search engine.

use super::{integer, numeral, starts, unit};
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::ops::Range;

#[derive(Default)]
pub(super) struct Hints {
    baidu: bool,
    baidu_products: Vec<String>,
    qihoo: bool,
    qianwen: Option<&'static str>,
    names: Vec<Alias>,
    peers: Vec<String>,
}

struct Alias {
    observed: String,
    span: Range<usize>,
    spelling: String,
}

impl Hints {
    pub fn from_phrases(phrases: &[&str]) -> Self {
        let mut hints = Self::default();
        for name in phrases
            .iter()
            .take(crate::context::MAX_HOTWORDS)
            .map(|p| p.trim())
        {
            if let Some(product) = name.strip_prefix("百度") {
                hints.baidu = true;
                if !product.is_empty() {
                    hints.baidu_products.push(product.into());
                }
            }
            hints.qihoo |= name.starts_with("三六零");
            if matches!(name, "通义千问" | "通義千問") {
                let (proper, short) = if name == "通义千问" {
                    ("通义千问", "通1000问")
                } else {
                    ("通義千問", "通1000問")
                };
                hints.qianwen = Some(proper);
                hints.names.push(Alias {
                    observed: short.into(),
                    span: 0..short.len(),
                    spelling: proper.into(),
                });
            }
            if name.chars().count() >= 2
                && name.chars().all(char::is_alphabetic)
                && !name.starts_with(numeral)
            {
                hints.peers.push(name.into());
            }
            if let Some(alias) = numeric_alias(name) {
                hints.names.push(alias);
            }
        }
        hints
            .names
            .sort_by_key(|a| core::cmp::Reverse(a.observed.len()));
        hints
    }

    pub fn from_sources(sources: &[(&str, f32)]) -> Self {
        // A title or caption is weaker evidence than a local unit of measure.
        let baidu = sources.iter().any(|&(s, w)| {
            w > 0.0
                && s.match_indices("百度")
                    .any(|(i, _)| !numeric_prefix(&s[..i]))
        });
        Self {
            baidu,
            ..Self::default()
        }
    }

    pub fn corrections(&self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut changes = Vec::new();
        let mut i = 0;
        while i < text.len() {
            let (left, rest) = text.split_at(i);
            let first = rest.chars().next().unwrap();
            if first.is_whitespace() {
                i += first.len_utf8();
                continue;
            }
            let before = left.trim_end_matches([' ', '\t']);
            if let Some(a) = self.names.iter().find(|a| rest.starts_with(&a.observed)) {
                changes.push((i + a.span.start..i + a.span.end, a.spelling.clone()));
                i += a.observed.len();
                continue;
            }
            if numeric_prefix(before) {
                i += first.len_utf8();
                continue;
            }
            if self.qihoo
                && rest.starts_with("360")
                && starts(
                    rest[3..].trim_start(),
                    &["安全", "浏览器", "瀏覽器", "杀毒", "殺毒", "卫士", "衛士"],
                )
            {
                changes.push((i..i + 3, "三六零".into()));
                i += 3;
                continue;
            }
            let Some(alias) = [
                "100度",
                "100 度",
                "１００度",
                "一百度",
                "摆渡",
                "擺渡",
                "白度",
                "百渡",
                "佰度",
                "百度",
            ]
            .into_iter()
            .find(|a| rest.starts_with(a)) else {
                i += first.len_utf8();
                continue;
            };
            let end = i + alias.len();
            let after = rest[alias.len()..].trim_start_matches([' ', '\t']);
            let measured = measurement(before);
            if !self.baidu && matches!(alias, "摆渡" | "擺渡" | "白度" | "百渡" | "佰度")
            {
                i = end;
                continue;
            }
            if alias == "百度" && measured {
                changes.push((i..end, "100度".into()));
            } else if !measured && !unit_suffix(after) {
                let peer = self.peer(after);
                let left_peer = before
                    .strip_suffix(['和', '合', '与', '與', '跟', '、'])
                    .is_some_and(|s| ends(s, COMPANIES) || self.has_peer(|name| s.ends_with(name)));
                let known_product = self.baidu_products.iter().any(|p| after.starts_with(p));
                if peer.is_some() || left_peer || known_product || brand(before, after, self.baidu)
                {
                    if left_peer && before.ends_with('合') {
                        changes.push((before.len() - '合'.len_utf8()..before.len(), "和".into()));
                    }
                    if alias != "百度" {
                        // Preserve 度's own timestamp when it already has the right spelling.
                        if alias.ends_with('度') && !alias.contains(' ') {
                            changes.push((i..end - '度'.len_utf8(), "百".into()));
                        } else {
                            changes.push((i..end, "百度".into()));
                        }
                    }
                    if let Some((len, replacement)) = peer {
                        let start = text.len() - after.len();
                        if after[..len] != replacement {
                            changes.push((start..start + len, replacement));
                        }
                        i = start + len;
                        continue;
                    }
                }
            }
            i = end;
        }
        changes
    }

    fn has_peer(&self, matches: impl Fn(&str) -> bool) -> bool {
        self.baidu
            && (self.peers.iter().any(|p| matches(p))
                || self.names.iter().any(|a| matches(&a.observed)))
    }

    // Only accept 合 as the conjunction 和 when the next entity is identifiable.
    fn peer(&self, after: &str) -> Option<(usize, String)> {
        let rest = after.strip_prefix(['和', '合', '与', '與', '跟', '、'])?;
        let link = &after[..after.len() - rest.len()];
        let join = if link == "合" { "和" } else { link };
        if starts(rest, COMPANIES) || self.has_peer(|name| rest.starts_with(name)) {
            return Some((link.len(), join.into()));
        }
        // 同一千万 is also an amount. Require both names in the list and a
        // coordination cue on the far side as well as the conjunction.
        if let Some(name) = self.qianwen.filter(|_| self.baidu) {
            let aliases = if name == "通义千问" {
                ["同一千万", "同1000万"]
            } else {
                ["同一千萬", "同1000萬"]
            };
            for alias in aliases {
                if rest.strip_prefix(alias).is_some_and(|tail| {
                    starts(tail, &["一起", "联合", "聯合", "共同", "分别", "分別"])
                }) {
                    return Some((link.len() + alias.len(), String::from(join) + name));
                }
            }
        }
        None
    }
}

// The letters on both sides anchor the spelling, e.g. 通义1000问 → 通义千问.
// Never synthesize aliases for bare numbers or a number followed by a unit.
fn numeric_alias(name: &str) -> Option<Alias> {
    let start = name.find(numeral)?;
    let suffix = name[start..].trim_start_matches(numeral);
    let prefix = &name[..start];
    if !prefix.ends_with(char::is_alphabetic)
        || !suffix.starts_with(char::is_alphabetic)
        || suffix.starts_with('度')
    {
        return None;
    }
    let raw = &name[start..name.len() - suffix.len()];
    let value = integer(raw).or_else(|| {
        let mut chars = raw.chars();
        let scale = unit(chars.next()?)?;
        chars.next().is_none().then(|| scale.to_string())
    })?;
    (raw != value).then(|| Alias {
        observed: String::from(prefix) + &value + suffix,
        span: start..start + value.len(),
        spelling: raw.into(),
    })
}

const COMPANIES: &[&str] = &[
    "腾讯",
    "騰訊",
    "阿里",
    "谷歌",
    "微软",
    "微軟",
    "字节",
    "字節",
    "华为",
    "華為",
    "京东",
    "京東",
    "搜狗",
    "通义千问",
    "通義千問",
    "小米",
    "美团",
    "美團",
];

fn ends(text: &str, cues: &[&str]) -> bool {
    cues.iter().any(|p| text.ends_with(p))
}

fn numeric_prefix(before: &str) -> bool {
    before.ends_with(['.', '．', '+', '-', '负', '負']) || before.ends_with(numeral)
}

fn measurement(before: &str) -> bool {
    // Restrict the check to the nearest predicate. Searching for the word
    // 水温 anywhere in the sentence would break 用百度搜索水温达到100度.
    let stem = before.trim_end_matches([
        '是', '到', '为', '為', '有', '达', '達', '了', '至', '近', '约', '約',
    ]);
    ends(before, &["升到", "降到", "升至", "降至"])
        || ends(
            stem,
            &[
                "温度", "溫度", "水温", "水溫", "气温", "氣溫", "摄氏", "攝氏", "华氏", "華氏",
                "零下", "加热", "加熱", "烧", "燒", "沸点", "沸點", "高温", "高溫", "角度", "旋转",
                "旋轉", "转动", "轉動", "近视", "近視", "远视", "遠視", "散光", "用电", "用電",
                "耗电", "耗電",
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

fn brand(before: &str, after: &str, hinted: bool) -> bool {
    // Product names are strong enough on their own. Weaker actions need
    // an explicit hotword, a matching source, or evidence on both sides.
    if starts(
        after,
        &[
            "地图",
            "地圖",
            "网盘",
            "網盤",
            "百科",
            "贴吧",
            "貼吧",
            "搜索",
            "搜尋",
            "一下",
            "知道",
            "文库",
            "文庫",
            "翻译",
            "翻譯",
            "云盘",
            "雲盤",
            "智能云",
            "智能雲",
            "浏览器",
            "瀏覽器",
        ],
    ) {
        return true;
    }
    let action = ends(
        before,
        &[
            "打开", "打開", "登录", "登錄", "登入", "访问", "訪問", "下载", "下載", "请用", "請用",
            "通过", "通過",
        ],
    );
    let product = starts(
        after,
        &[
            "搜",
            "查",
            "上搜",
            "上查",
            "官网",
            "官網",
            "公司",
            "集团",
            "集團",
            "发布",
            "發佈",
            "推出",
            "的产品",
            "的產品",
            "的股价",
            "的股價",
            "是一家",
            "是一个搜索",
            "是一個搜尋",
        ],
    );
    let workplace = before.ends_with(['在', '去'])
        && starts(
            after,
            &[
                "工作", "上班", "任职", "任職", "实习", "實習", "面试", "面試",
            ],
        );
    let online = before.ends_with(['在', '到']) && after.starts_with(['上', '里', '裡']);
    let lookup = before.ends_with(['用', '上', '在']) && product;
    let standalone =
        after.is_empty() || after.starts_with(['，', '。', '、', '！', '？', '吧', '看']);
    workplace
        || lookup
        || action && product
        || hinted && (online || product || action && standalone)
}

#[cfg(test)]
mod tests {
    use super::super::ChineseItn;
    use crate::{Word, normalize_zh, normalize_zh_with_hotwords};

    fn with_names(text: &str) -> String {
        normalize_zh_with_hotwords(text, &["百度", "通义千问", "三六零", "云启科技"])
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
            (
                "打開１００度地圖，再用100 度搜尋。",
                "打開百度地圖，再用百度搜尋。",
            ),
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
            (
                "打开一百度地图，用水温一百度的水。",
                "打开百度地图，用水温100度的水。",
            ),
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
        assert_eq!(
            with_names("水温一百度，烤箱两百度。"),
            "水温100度，烤箱200度。"
        );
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
            "百度地图，打开100度，通义1000问。"
        );
        assert_eq!(
            with_names("通义1000问合100度地图，360安全卫士"),
            "通义千问和百度地图，三六零安全卫士"
        );
        assert_eq!(
            normalize_zh_with_hotwords("星100云和100朵云", &["星百云"]),
            "星百云和100朵云"
        );
        assert_eq!(
            normalize_zh_with_hotwords("100度飞桨和天宫1号，1号开会", &["百度飞桨", "天宫一号"]),
            "百度飞桨和天宫一号，1号开会"
        );
        assert_eq!(
            with_names("100度合同1000万一起发布新产品"),
            "百度和通义千问一起发布新产品"
        );
        assert_eq!(
            normalize_zh_with_hotwords("100度合同1000万一起发布新产品", &["百度"]),
            "100度合同1000万一起发布新产品"
        );
        assert_eq!(
            normalize_zh_with_hotwords("100度合同1000萬一起發佈", &["百度", "通義千問"]),
            "百度和通義千問一起發佈"
        );
    }

    #[test]
    fn changes_preserve_times_and_punctuation() {
        let mut itn = ChineseItn::new();
        itn.protect(&["百度", "通义千问"]);
        let words: Vec<Word> = [
            "打", "开", "100", "度", "地", "图，", "通", "义", "1000", "问。",
        ]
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
