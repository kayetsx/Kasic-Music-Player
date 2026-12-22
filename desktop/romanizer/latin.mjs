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
  const japanese = async (line) => {
    words ??= (async () => { const a = new Analyzer({ dictPath: dict }); await a.init(); return a; })();
    const tokens = await (await words).parse(line);
    let kana = '';
    tokens.forEach((t, i) => { kana += (i && !ending(t, tokens[i - 1]) ? ' ' : '') + (t.pronunciation || t.reading || t.surface_form); });
    return Kuroshiro.Util.kanaToRomaji(kana, 'hepburn');
  };
  const letters = (line) => transliterate(line);
  const romanizer = createRomanizer({ engines: {
    japanese,
    chinese: (line) => pinyin(line, { toneType: 'symbol', nonZh: 'consecutive' }),
    arabic: letters, hebrew: letters, bengali: letters, malayalam: letters, other: letters,
  } });
  /** One answer for each line; empty where it adds nothing. */
  return async (lines) => (await romanizer.romanizeLines(lines)).lines.map((l, i) => {
    l = l.replace(/\s+/g, ' ').replace(/ ([,.!?、。，！？」』)])/g, '$1').trim();
    return l.toLowerCase() === lines[i].trim().toLowerCase() ? '' : l;
  });
}
