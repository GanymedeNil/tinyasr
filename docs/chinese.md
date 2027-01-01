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
4. 录音或选择音视频文件。修改词表、权重或「中文数字、日期和时间转换」后，可重新选择同一个文件比较结果。

## 导出字幕

录音停止或文件转写完成后，转写框上方会显示字幕句数。点击「导出 SRT」或「导出 VTT」下载 UTF-8 字幕文件。上传文件沿用原文件名，例如 `会议.webm` 对应 `会议.srt` 或 `会议.vtt`。录音字幕与「Save audio」保存的 WAV 同名。页面有多段录音时，用下拉框选择要导出的那一段，每段都使用自己的时间轴。

字幕按句号、问号、感叹号等句末标点和换行分段，句尾引号留在原句。缺少标点时，至少 1.5 秒的停顿也可以分段。每句从首个字词的起始时间到末个字词的结束时间，使用相对于音频开头的时码。时间显示到毫秒，实际对齐精度取决于识别模型。导出完全在浏览器内完成。

## 热词怎样生效

解码器在束搜索中给可能组成热词的候选加分。它能匹配句中无空格的汉字、带词首标记的词，以及整词和逐字两种切分。匹配中断或到结尾还没匹配完整时，会撤销未完成部分的加分。

- 最多读取前 64 条显式热词。每条编码最多 12 个模型 token。当前字形的词表无法编码的词会跳过。
- 热词需要 `beam > 1`。网页有热词时使用 4，留空时使用 1。实时录音最末尾的临时文字仍用贪心解码，后续重解码和最终提交才会体现热词。
- 热词会提高候选的分数，无法保证一定命中。例如模型可能把品牌「百度」听成「100度」。为保留真实温度，程序不会把所有「100度」都替换成品牌名。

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
    let phrases = ["李沐阳", "云启科技", "通义千问"];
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
}
```

调用 `set_context_phrases(&[], 0.0)` 清除词表。`set_context` 适合从标题或简介提取候选，短词、常用整词可能被过滤。两种设置会相互覆盖。单独调用 `normalize_zh` 只处理文本，无需加载模型。

## C 和 WebAssembly

使用 `cargo build --release --features c-api` 构建原生库。创建会话或文件时，`beam` 传 0 使用默认值 4。创建成功后，在送入音频前调用[头文件](../include/tinyasr.h)中的接口。

```c
const char *words = "李沐阳、云启科技\n通义千问";
tinyasr_session_set_hotwords(session, words, 2.0f);
tinyasr_session_set_chinese_itn(session, 1);
tinyasr_file_set_hotwords(file, words, 2.0f);
tinyasr_file_set_chinese_itn(file, 1);
```

词表为 UTF-8 字符串，传 `NULL` 或空字符串清除。库的权重参数传非正数时使用 1.3。数字转换传 0 关闭。

## 验证与重新构建

```sh
node --test web/subtitles.test.cjs
cargo test --features c-api
cargo build --release --no-default-features --features c-api

# 仅在需要更新网页中的四个 WASM 文件时执行
rustup component add rust-src --toolchain nightly
rustup target add wasm32-unknown-unknown --toolchain nightly
RUSTUP_TOOLCHAIN=nightly CARGO_UNSTABLE_TRIM_PATHS=true ./web/build.sh
```

可录制「二零二四年五月二十号下午三点半，云启科技召开会议，全年收入一千两百三十四万元，同比增长百分之十二点五」，用同一份音频分别核对热词「云启科技」、时刻「下午3:30」、金额「1234万元」和百分比「12.5%」。关闭数字转换后再试，确认「3点半」是否由模型直接输出。
