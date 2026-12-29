// What stands on the other person's buttons, in their language: say a line
// again, copy it, back to the newest line, write, what their box is for, show it,
// not now. Not read by native speakers yet (docs/design/translator-app.md, Phrases)
const WORDS = {
  en: ["Say again", "Copy", "Newest", "Type", "Type or paste text", "Show", "Cancel"],
  zh: ["再说一遍", "复制", "最新", "输入", "请在这里输入", "显示", "取消"],
  id: ["Ulangi", "Salin", "Terbaru", "Tulis", "Tulis di sini", "Tampilkan", "Batal"],
  ms: ["Ulang", "Salin", "Terbaharu", "Tulis", "Tulis di sini", "Tunjukkan", "Batal"],
  cs: ["Zopakovat", "Kopírovat", "Nejnovější", "Psát", "Pište sem", "Ukázat", "Zrušit"],
  es: ["Repetir", "Copiar", "Lo último", "Escribir", "Escriba aquí", "Mostrar", "Cancelar"],
  fr: ["Répéter", "Copier", "Dernier", "Écrire", "Écrivez ici", "Afficher", "Annuler"],
  nl: ["Herhalen", "Kopiëren", "Nieuwste", "Typen", "Typ hier", "Tonen", "Annuleren"],
  pt: ["Repetir", "Copiar", "Mais recente", "Escrever", "Escreva aqui", "Mostrar", "Cancelar"],
  vi: ["Nói lại", "Sao chép", "Mới nhất", "Viết", "Viết ở đây", "Hiện", "Hủy"],
  tr: ["Tekrarla", "Kopyala", "En yeni", "Yaz", "Buraya yazın", "Göster", "İptal"],
  ru: ["Повторить", "Копировать", "Последнее", "Написать", "Напишите здесь", "Показать", "Отмена"],
  uk: ["Повторити", "Копіювати", "Останнє", "Написати", "Напишіть тут", "Показати", "Скасувати"],
  ar: ["إعادة", "نسخ", "الأحدث", "اكتب", "اكتب هنا", "عرض", "إلغاء"],
  ko: ["다시 듣기", "복사", "최신", "쓰기", "여기에 쓰세요", "보이기", "취소"],
  ja: ["もう一度", "コピー", "最新", "入力", "ここに入力してください", "表示", "キャンセル"],
};
const KEYS = ["again", "copy", "newest", "write", "here", "show", "cancel"];
export const wordsOf = (lang) => Object.fromEntries((WORDS[lang] ?? WORDS.en).map((w, i) => [KEYS[i], w]));
