// Build captions from final, timed ASR words, before rendering them as HTML.
// One media source per timeline. All cue times are integer milliseconds.
const Subtitles = (() => {
  const terminal = /[.!?。！？؟।॥។៕။።։۔།…]["'»”’」』》）)\]}]*$/u;
  const trailing = /^[.!?。！？、，,;:；：؟।॥។៕။።։۔།…"'»”’」』》）)\]}]+$/u;

  function endsSentence(text, next) {
    if (!terminal.test(text)) return false;
    if (!next || !text.endsWith(".")) return true;
    // Do not split decimals, initials, or common titles before a name.
    if (/\d\.$/.test(text) && next.join && /^\d/.test(next.text)) return false;
    if (/^(?:Mr|Mrs|Ms|Dr|Prof|Sr|Jr|e\.g|i\.e)\.$/i.test(text)) return false;
    if (/^(?:[A-Z]\.)+$/.test(text) && /^[a-zA-Z]/.test(next.text)) return false;
    return true;
  }

  function cues(words) {
    const result = [];
    let text = "", start = 0, end = 0, ended = false;
    function flush() {
      if (text && !trailing.test(text)) {
        const from = Math.max(0, result.at(-1)?.end || 0, Math.round(start * 1000));
        result.push({ text, start: from, end: Math.max(from + 1, Math.round(end * 1000)) });
      }
      text = "";
      ended = false;
    }
    for (let i = 0; i < words.length; i++) {
      const w = words[i];
      if (/^\s*[\r\n]\s*$/.test(w.text)) { flush(); continue; }
      const part = w.text.trim().replace(/\s+/g, " ");
      if (!part || !Number.isFinite(w.start) || !Number.isFinite(w.end)) continue;
      const punctuation = trailing.test(part);
      // Defer the cut so a separate closing quote or second "!" stays with
      // the sentence. A long silence also separates unpunctuated speech.
      const pause = w.start - end >= 1.5 && !/[,，、:：;；]$/.test(text);
      if (text && !punctuation && (ended || pause)) flush();
      if (!text) start = w.start;
      text += (text && !w.join && !punctuation ? " " : "") + part;
      end = w.end;
      ended = ended || endsSentence(part, words[i + 1]);
    }
    flush();
    return result;
  }

  function timestamp(ms, separator) {
    const two = n => String(n).padStart(2, "0");
    return [Math.floor(ms / 3600000), Math.floor(ms / 60000) % 60, Math.floor(ms / 1000) % 60]
      .map(two).join(":") + separator + String(ms % 1000).padStart(3, "0");
  }

  function format(captions, type) {
    const vtt = type === "vtt", separator = vtt ? "." : ",";
    const lines = vtt ? ["WEBVTT", ""] : [];
    for (const [i, { start, end, text }] of captions.entries()) {
      if (!vtt) lines.push(String(i + 1));
      lines.push(timestamp(start, separator) + " --> " + timestamp(end, separator));
      // WebVTT cue text is parsed as markup. Keep literal text and arrows safe.
      lines.push(vtt ? text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;") : text, "");
    }
    const newline = vtt ? "\n" : "\r\n";
    return lines.join(newline) + newline;
  }

  return { cues, format };
})();
if (typeof module !== "undefined") module.exports = Subtitles;
