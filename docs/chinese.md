# 中文热词与逆文本规范化

录音和文件转写共用中文模型 `models/zh.tzf.gz`。选择 `zh-Hans` 时填简体词，选择 `zh-Hant` 时填繁体词。两项功能可以独立使用。

## 在浏览器试用

仓库已包含编译好的 WebAssembly 文件。在仓库根目录运行以下命令。

```sh
python3 -m http.server 8000 --bind 127.0.0.1
```

1. 打开 [TinyASR 本地演示](http://127.0.0.1:8000/web/)，选择 Chinese 和所需字形。
2. 填入人名、地名或产品名。每行一个，也可以用逗号、顿号、分号或制表符分隔。简体示例为 `李沐阳、云启科技、通义千问`，繁体示例为 `李沐陽、雲啟科技、通義千問`。
3. 权重从 2.0 开始。漏识别时可以试 2.5，误插入热词时调低。文字留空会关闭热词。
4. 录音或选择音视频文件。修改词表、权重或「中文数字、日期、时间转换与拼音纠错」后，可重新选择同一个文件比较结果。

## 热词怎样生效

解码器在束搜索中给可能组成热词的候选加分。它能匹配句中无空格的汉字、带词首标记的词，以及整词和逐字两种切分。匹配中断或到结尾还没匹配完整时，会撤销未完成部分的加分。

- 最多读取前 64 条显式热词。每条编码最多 12 个模型 token。当前模型无法编码的词会跳过解码加分，仍可参与下述拼音匹配。
- 解码加分需要 `beam > 1`。网页有热词时使用 4，留空时使用 1。实时录音最末尾的临时文字仍用贪心解码，后续重解码和最终提交才会用到热词加分。
- 热词无法保证命中。很短的录音配合多个高权重热词时，可能会多识别出一个词。建议只填与本段话相关的词，遇到误插入可以将权重调到 1.3。

## 用自定义热词做拼音纠错

在「中文热词」里填入想要的写法，例如 `张炜、林语彤`。保持转换开关开启，试读「请联系张炜老师，再邀请林语彤一起参加会议」。换成 `章玮、林羽童` 再转写同一段录音，即可比较两组写法。**留空词表会停用网页的拼音纠错**，数字转换仍然生效。程序没有内置品牌名单。

| 识别文字 | 用户热词 | 纠错结果 |
| --- | --- | --- |
| 请联系张伟老师 | 张炜 | 请联系张炜老师 |
| 请联系张玮 | 张伟、张炜 | 请联系张玮（候选同分） |
| 张炜在吗，联系张玮 | 张伟、张炜 | 张炜在吗，联系张炜 |
| 请联系蓝海之星 | 南海之星 | 请联系南海之星 |
| 打开星辰助手 | 星宸助手 | 打开星宸助手 |
| 天宫1号，1号开会 | 天宫一号 | 天宫一号，1号开会 |
| 请用100度搜索水温达到100度 | 百度 | 请用百度搜索水温达到100度 |
| 100度地图 | 留空 | 100度地图 |
| 100度电，近视100度，1100度 | 百度 | 100度电，近视100度，1100度 |

### 匹配方式和边界

解码时参考 [WeNet 的热词图](https://github.com/wenet-e2e/wenet/blob/main/docs/context.md)加分。解码后参考 [FunASR 的热词后处理](https://github.com/modelscope/FunASR/blob/main/funasr/utils/postprocess_hotwords.py)，先预计算热词读音，再从文本中找候选、保护已经匹配的原词、处理冲突。TinyASR 的[匹配器](../src/itn/homophones.rs)使用逐音节加权距离，分值和 FunASR 的字符串相似度不能直接对比。

1. 前 64 个热词中，长度为 2 到 24 个字符、含汉字且只含字母或数字的词参与拼音纠错。只需填写目标写法。单字、含空格或标点的词仍可参与解码加分。
2. [字音表](../src/itn/pinyin.rs)忽略声调，保留多音字的候选读音。常见混淆包括平翘舌、`n/l` 和前后鼻音。每个窗口最多容许一处近音，平均相似度至少 85%。两字词要求同音和上下文线索。近音词也需要「联系」「打开」「老师」「公司」等线索或并列名称支持。
3. 数字按整串匹配，可尝试逐位读法和数值读法。测量、角度、金额等线索优先。拼音相同时比较相同字数、同一句附近已经出现的热词。不同写法仍同分时保留原文，词表顺序不决定结果。
4. 每个转写片段独立处理，保留标点及等长替换的逐字时间戳。无法判断所有多音字语义，也不补写普通漏字。短词缺少线索时可能保持原样。热词权重只调整解码加分，关闭转换开关会同时停用数字转换和拼音纠错。

拼音表由 [Unicode Unihan 17.0](https://www.unicode.org/reports/tr38/) 的 `kMandarin`、`kTGHZ2013`、`kXHC1983` 和 `kHanyuPinlu` 生成，覆盖基本区和扩展 A 区共 26,711 个汉字，约 58 KiB。表和[数据许可](../src/itn/UNICODE-LICENSE.txt)随库分发，运行时无需联网、Python 或额外模型。开发者可用[生成脚本](../tools/make_pinyin.py)和 [Unihan.zip](https://www.unicode.org/Public/17.0.0/ucd/Unihan.zip) 重建。

## 数字转换

中文转写默认开启逆文本规范化（ITN），与搜索宽度无关。程序在每个输出片段内处理，保留标点。合并后的词沿用第一个词的起始时间和连接方式，以及末词的结束时间。已经识别成阿拉伯数字的内容通常保持原样。关闭后可直接查看模型输出，其中也可能已有数字。

| 输入 | 输出 |
| --- | --- |
| 二〇二四年十二月三十一日 | 2024年12月31日 |
| 两千零二十四年，合作了二十年 | 2024年，合作了20年 |
| 下午三点半，早上八点零五分 | 下午3:30，早上8:05 |
| 七時三十分二十秒 | 7:30:20 |
| 一百二元，一百零二元 | 120元，102元 |
| 两千五百万元 | 2500万元 |
| 百分之十二点五，三分之一 | 12.5%，1/3 |
| 编号零零七，负三点零五米 | 编号007，-3.05米 |
| 星期五，一点也不难 | 星期五，一点也不难 |

本实现参考了 [FunASR 的中文基数规则](https://github.com/modelscope/FunASR/blob/main/fun_text_processing/inverse_text_normalization/zh/taggers/cardinal.py)和[日期规则](https://github.com/modelscope/FunASR/blob/main/fun_text_processing/inverse_text_normalization/zh/taggers/date.py)，以及 [WeTextProcessing 的分类与转换流程](https://github.com/wenet-e2e/WeTextProcessing/blob/master/itn/README.md)、[时间歧义处理](https://github.com/wenet-e2e/WeTextProcessing/blob/master/itn/chinese/rules/time.py)和[分数处理](https://github.com/wenet-e2e/WeTextProcessing/blob/master/itn/chinese/rules/fraction.py)。

[Rust 实现](../src/itn.rs)直接解析识别结果，无需额外词图或运行时。它先保护已匹配的显式热词，再识别时刻、分数和百分比，最后处理普通数字。日期保留「年月日」，时间保留「上午」「下午」。孤立的汉字数字和有歧义的短语会尽量保留。跨分段的数字可能分开处理，口语省略和同音字也可能影响结果。

## Rust

先解压模型。以下示例使用标准库和 16 kHz 单声道 `f32` 音频。

```sh
mkdir -p target
gzip -dc models/zh.tzf.gz > target/zh.tzf
gzip -dc models/silero_vad.onnx.gz > target/silero_vad.onnx
```

```rust
use tinyasr::{Models, Session, Transcription, DEFAULT_BEAM};

fn transcribe(pcm: &[f32]) -> Vec<tinyasr::Word> {
    let m = Models::load_file("target/zh.tzf", "target/silero_vad.onnx").unwrap();
    let phrases = ["张炜", "林语彤", "云启科技"];
    let mut file = Transcription::new(&m, "zh-Hans", DEFAULT_BEAM).unwrap();
    file.set_context_phrases(&phrases, 2.0);
    file.set_chinese_itn(true);
    file.push(pcm);
    file.finish();
    file.flatten().collect()
}

fn configure_live(session: &mut Session<'_>) {
    session.set_context_phrases(&["雲啟科技", "通義千問"], 2.5); // zh-Hant
    session.set_chinese_itn(true);
}

fn main() {
    assert_eq!(tinyasr::normalize_zh("二〇二四年五月一日"), "2024年5月1日");
    assert_eq!(
        tinyasr::normalize_zh_with_hotwords("请联系张伟老师", &["张炜"]),
        "请联系张炜老师"
    );
    assert_eq!(
        tinyasr::normalize_zh_with_hotwords("打开100度，水温100度", &["百度"]),
        "打开百度，水温100度"
    );
}
```

调用 `set_context_phrases(&[], 0.0)` 清除词表。`set_context` 适合从标题或简介提取候选，短词、常用整词可能被过滤。拼音匹配也会使用正权重来源中按标点和空格分隔的短语。需要精确指定目标写法时，建议直接使用热词列表。两种设置会相互覆盖。单独调用 `normalize_zh` 或 `normalize_zh_with_hotwords` 只处理文本，无需加载模型。

## C 和 WebAssembly

使用 `cargo build --release --features c-api` 构建原生库。创建会话或文件时，`beam` 传 0 使用默认值 4。创建成功后，在送入音频前调用[头文件](../include/tinyasr.h)中的接口。

```c
const char *words = "李沐阳、云启科技\n通义千问";
tinyasr_session_set_hotwords(session, words, 2.0f);
tinyasr_session_set_chinese_itn(session, 1);
tinyasr_file_set_hotwords(file, words, 2.0f);
tinyasr_file_set_chinese_itn(file, 1);
```

词表为 UTF-8 字符串，传 `NULL` 或空字符串清除。库的权重参数传非正数时使用 1.3。`set_chinese_itn` 传 0 关闭数字转换和拼音纠错。

## 验证与重新构建

```sh
cargo test --features c-api
cargo build --release --no-default-features --features c-api

# 仅在需要更新网页中的四个 WASM 文件时执行
rustup component add rust-src --toolchain nightly
rustup target add wasm32-unknown-unknown --toolchain nightly
RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_TRIM_PATHS=true ./web/build.sh
```

可录制「二零二四年五月二十号下午三点半，云启科技召开会议，全年收入一千两百三十四万元，同比增长百分之十二点五」，用同一份音频分别核对热词「云启科技」、时刻「下午3:30」、金额「1234万元」和百分比「12.5%」。关闭数字转换后再试，确认「3点半」是否由模型直接输出。
