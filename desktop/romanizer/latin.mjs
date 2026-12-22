// Lyrics in Latin letters with lyric-romanizer, and what song lines need on top of it.
import { createRomanizer } from 'lyric-romanizer';
import Kuroshiro from '@sglkc/kuroshiro';
import Analyzer from '@sglkc/kuroshiro-analyzer-kuromoji';
import { pinyin } from 'pinyin-pro';
import { transliterate } from 'transliteration';

/** Endings belong to the word before them: 会い・たかっ・た is one word, aitakatta. */
const alone = /^(だ|だっ|だろ|な|なら|です|でし|でしょ|じゃ|らしい)$/;
const ending = (t, before) => /[ぁ-んァ-ヶー一-鿿々]$/.test(before.surface_form) && (/[っッ]$/.test(before.surface_form)
  || t.pos === '助動詞' && !alone.test(t.surface_form) || t.pos_detail_1 === '接尾' || t.pos === '動詞' && t.pos_detail_1 === '非自立' && /^(て|で|ちゃ|じゃ|と[いかきくけこ])/.test(t.surface_form) || t.pos_detail_1 === '接続助詞' && /^(て|で|ば|ちゃ)$/.test(t.surface_form));

export function createLatin(dict) {
  let words;
  /** line -> [original, Latin letters] for each word, where we know it */
  const parts = new Map();
  const join = (pairs) => pairs.map((p) => p[1]).join(' ');
  const japanese = async (line) => {
    words ??= (async () => { const a = new Analyzer({ dictPath: dict }); await a.init(); return a; })();
    const tokens = await (await words).parse(line);
    const found = [];
    tokens.forEach((t, i) => {
      if (!i || !ending(t, tokens[i - 1])) found.push(['', '']);
      const word = found.at(-1);
      word[0] += t.surface_form; word[1] += t.pronunciation || t.reading || t.surface_form;
    });
    for (const w of found) w[1] = Kuroshiro.Util.kanaToRomaji(w[1], 'hepburn');
    parts.set(line, found);
    return join(found);
  };
  const letters = (line) => transliterate(line);
  const romanizer = createRomanizer({ engines: {
    japanese,
    chinese: (line) => {
      const found = line.match(/\p{Script=Han}+|[^\p{Script=Han}]+/gu).flatMap((run) => /\p{Script=Han}/u.test(run) ? pinyin(run, { type: 'array' }).map((p, i) => [[...run][i], p]) : [[run, run]]);
      parts.set(line, found);
      return join(found);
    },
    arabic: letters, hebrew: letters, bengali: letters, malayalam: letters, other: letters,
  } });
  const size = (text) => new TextEncoder().encode(text).length;
  /**
   * One answer for each line, its text empty where it adds nothing. `marks` say how far the Latin letters are
   * when the original is sung up to somewhere: [end in the original, end in the Latin letters], in UTF-8 bytes.
   */
  return async (lines) => (await romanizer.romanizeLines(lines)).lines.map((latin, i) => {
    const line = lines[i], from = line.match(/\S+/g) ?? [], to = latin.match(/\S+/g) ?? [];
    // most scripts put spaces between words, and keep them
    const pairs = parts.get(line) ?? (from.length === to.length ? from.map((w, k) => [w, to[k]]) : [[line, latin]]);
    let text = '', at = 0;
    const marks = [];
    for (const [original, letters] of pairs) {
      const word = letters.replace(/\s+/g, ' ').trim();
      at = line.indexOf(original, at) + original.length;
      if (!word) continue;
      text += (text && !/^[,.!?、。，！？」』)]/.test(word) ? ' ' : '') + word;
      marks.push([size(line.slice(0, at)), size(text)]);
    }
    return text.toLowerCase() === line.trim().toLowerCase() ? { text: '', marks: [] } : { text, marks };
  });
}
