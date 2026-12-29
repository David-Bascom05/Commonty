// Phrases that need no download: English and the same in Mandarin, as one
// says them to a stranger
const PHRASES = [
  ["Hello.", "你好。"],
  ["Thank you.", "谢谢。"],
  ["Sorry, I don't speak Chinese.", "对不起，我不会说中文。", "Sorry, I don't speak English.", "对不起，我不会说英语。"],
  ["Please wait a moment.", "请稍等一下。"],
  ["Please write it down.", "请写下来。"],
  ["Please speak more slowly.", "请说慢一点。"],
  ["Where is the toilet?", "请问洗手间在哪里？"],
  ["Where is the subway station?", "请问地铁站在哪里？"],
  ["Please take me to this address.", "请带我去这个地址。"],
  ["How much is this?", "这个多少钱？"],
  ["Can I pay by card?", "可以刷卡吗？"],
  ["The menu, please.", "请给我菜单。"],
  ["I would like this one.", "我要这个。"],
  ["The bill, please.", "请结账。"],
  ["Is there Wi-Fi here?", "这里有无线网络吗？"],
  ["I am lost.", "我迷路了。"],
  ["Please help me.", "请帮帮我。"],
  ["Please call an ambulance.", "请叫救护车。"],
  ["Please call the police.", "请报警。"],
];

/// [what the person reads, what the other one does]
export const phrasesFor = (yours) => PHRASES.map((p) => (yours === "en" ? [p[0], p[1]] : [p[3] ?? p[1], p[2] ?? p[0]]));
