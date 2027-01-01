const { test } = require("node:test");
const assert = require("node:assert/strict");
const { cues, format } = require("./subtitles.js");

const word = (text, start, end, join = true) => ({ text, start, end, join });

test("Chinese sentences keep punctuation, clocks, decimals and the final fragment", () => {
  const words = [
    word("下", 0.08, 0.24), word("午", 0.24, 0.48), word("3:30，", 0.48, 1.52),
    word("增长", 1.6, 1.88), word("12.5%。", 2.04, 2.76), word("“好", 3, 3.28),
    word("吗？", 3.28, 3.56), word("”", 3.56, 3.6), word("好的！", 4, 4.8),
    word("未完", 5, 5.56),
  ];
  assert.deepEqual(cues(words), [
    { text: "下午3:30，增长12.5%。", start: 80, end: 2760 },
    { text: "“好吗？”", start: 3000, end: 3600 },
    { text: "好的！", start: 4000, end: 4800 },
    { text: "未完", start: 5000, end: 5560 },
  ]);
});

test("word spacing, abbreviations and punctuation-only tokens", () => {
  const words = [
    word("Dr.", 0, .25), word("Wu", .25, .4, false), word("says", .5, .6, false),
    word("3.", .6, .75, false), word("14.", .75, 1), word("OK", 1.1, 1.3, false),
    word("?", 1.3, 1.4, false), word("!", 1.4, 1.45), word("Yes.", 1.5, 1.9, false),
  ];
  assert.deepEqual(cues(words).map(c => c.text), ["Dr. Wu says 3.14.", "OK?!", "Yes."]);
});

test("line breaks and pauses split incomplete speech without empty captions", () => {
  const words = [
    word("\n\n", 0, 0), word("第一段", 0, .5), word("\n", 0, 0),
    word("第二段，", .6, 1), word("继续", 3, 4), word("停顿后", 5.5, 6),
  ];
  assert.deepEqual(cues(words), [
    { text: "第一段", start: 0, end: 500 },
    { text: "第二段，继续", start: 600, end: 4000 },
    { text: "停顿后", start: 5500, end: 6000 },
  ]);
  assert.deepEqual(cues([word("\n", 0, 0), word("。", 0, 0), word(" ", 0, 0)]), []);
  assert.deepEqual(cues([]), []);
});

test("times round once, do not overlap and carry across hour boundaries", () => {
  const result = cues([word("甲。", -1, .4004), word("乙。", .3999, .4), word("丙", 3599.9999, 3600.052)]);
  assert.deepEqual(result, [
    { text: "甲。", start: 0, end: 400 },
    { text: "乙。", start: 400, end: 401 },
    { text: "丙", start: 3600000, end: 3600052 },
  ]);
});

test("SRT has numbered blocks, comma milliseconds and blank lines", () => {
  const result = cues([word("第一句。", .2, 1.05), word("第二句！", 3661.1246, 3663)]);
  assert.equal(format(result, "srt"),
    "1\r\n00:00:00,200 --> 00:00:01,050\r\n第一句。\r\n\r\n" +
    "2\r\n01:01:01,125 --> 01:01:03,000\r\n第二句！\r\n\r\n");
});

test("VTT header, dot milliseconds and literal text", () => {
  const result = cues([word("A & B --> <C>.", .2, 1.05), word("第二句！", 3661.1246, 3663)]);
  assert.equal(format(result, "vtt"),
    "WEBVTT\n\n00:00:00.200 --> 00:00:01.050\nA &amp; B --&gt; &lt;C&gt;.\n\n" +
    "01:01:01.125 --> 01:01:03.000\n第二句！\n\n");
});
