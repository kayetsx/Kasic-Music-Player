import assert from 'node:assert';
import { resolveKuromojiDictDir } from 'lyric-romanizer/dict';
import { createLatin } from './latin.mjs';
const latin = createLatin(resolveKuromojiDictDir());
for (const [lines, want] of [
  [['僕の心の全てを奪った', '東京は夜の七時', '夢ならばどれほどよかったでしょう', '会いたかった、ずっと', '匂いが離れない', '忘れられないの', '待っています', '戻らない幸せがあることを', '君のことが好きだった', '信じてる', '忘れちゃった', '東京', 'Oh yeah', ''], ["boku no kokoro no subete o ubatta", "tōkyō wa yoru no nanaji", "yume naraba dorehodo yokatta deshou", "aitakatta, zutto", "nioi ga hanarenai", "wasurerarenai no", "matte imasu", "modoranai shiawase ga aru koto o", "kimi no koto ga suki datta", "shinjiteru", "wasurechatta", "tōkyō", "", ""]],
  [['안녕 내 사랑', '같이 가자 baby'], ["annyeong nae sarang", "gati gaja baby"]],
  [['你好 我想你', 'Hello 你好 baby'], ["nǐ hǎo wǒ xiǎng nǐ", "Hello nǐ hǎo baby"]],
  [['Привет, как дела'], ["Privet, kak dela"]],
  [['तुम ही हो'], ["tuma hī ho"]],
  [['حبيبي', 'שלום'], ["Hbyby", "shlvm"]],
]) { const got = await latin(lines); assert.deepEqual(got.map((l) => l.text), want); }
// how far each word reaches, in bytes: 3 for a kana, a kanji or a hangul, 1 for a space
const marks = async (line) => (await latin([line]))[0].marks;
assert.deepEqual(await marks('君が 好きだった'), [[3, 4], [6, 7], [13, 12], [22, 18]]); // kimi ga suki datta
assert.deepEqual(await marks('같이 가자'), [[6, 4], [13, 9]]); // gati gaja
assert.deepEqual(await marks('我想你'), [[3, 3], [6, 10], [9, 14]]); // wǒ xiǎng nǐ
console.log('romanizer ok');
