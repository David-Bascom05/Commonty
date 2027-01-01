// What stands on the other person's buttons, in their language: say a line
// again, copy it, back to the newest line, write, what their box is for, show it,
// not now; and the sign on a word that may be wrong. Not read by native speakers yet
// (docs/design/translator-app.md, Phrases)
const WORDS = {
  en: ["Say again", "Copy", "Newest", "Type", "Type or paste text", "Show", "Cancel", "Check this", "yes or no?"],
  zh: ["再说一遍", "复制", "最新", "输入", "请在这里输入", "显示", "取消", "请核对", "是还是不是？"],
  id: ["Ulangi", "Salin", "Terbaru", "Tulis", "Tulis di sini", "Tampilkan", "Batal", "Periksa ini", "ya atau tidak?"],
  ms: ["Ulang", "Salin", "Terbaharu", "Tulis", "Tulis di sini", "Tunjukkan", "Batal", "Semak ini", "ya atau tidak?"],
  cs: ["Zopakovat", "Kopírovat", "Nejnovější", "Psát", "Pište sem", "Ukázat", "Zrušit", "Ověřte si", "ano, nebo ne?"],
  es: ["Repetir", "Copiar", "Lo último", "Escribir", "Escriba aquí", "Mostrar", "Cancelar", "Compruebe esto", "¿sí o no?"],
  fr: ["Répéter", "Copier", "Dernier", "Écrire", "Écrivez ici", "Afficher", "Annuler", "À vérifier", "oui ou non ?"],
  nl: ["Herhalen", "Kopiëren", "Nieuwste", "Typen", "Typ hier", "Tonen", "Annuleren", "Controleer dit", "ja of nee?"],
  pt: ["Repetir", "Copiar", "Mais recente", "Escrever", "Escreva aqui", "Mostrar", "Cancelar", "Confira isto", "sim ou não?"],
  vi: ["Nói lại", "Sao chép", "Mới nhất", "Viết", "Viết ở đây", "Hiện", "Hủy", "Hãy kiểm tra", "có hay không?"],
  tr: ["Tekrarla", "Kopyala", "En yeni", "Yaz", "Buraya yazın", "Göster", "İptal", "Bunu kontrol edin", "evet mi, hayır mı?"],
  ru: ["Повторить", "Копировать", "Последнее", "Написать", "Напишите здесь", "Показать", "Отмена", "Проверьте", "да или нет?"],
  uk: ["Повторити", "Копіювати", "Останнє", "Написати", "Напишіть тут", "Показати", "Скасувати", "Перевірте", "так чи ні?"],
  ar: ["إعادة", "نسخ", "الأحدث", "اكتب", "اكتب هنا", "عرض", "إلغاء", "تحقق من هذا", "نعم أم لا؟"],
  ko: ["다시 듣기", "복사", "최신", "쓰기", "여기에 쓰세요", "보이기", "취소", "확인하세요", "예, 아니요?"],
  ja: ["もう一度", "コピー", "最新", "入力", "ここに入力してください", "表示", "キャンセル", "ご確認ください", "はい、いいえ？"],
};
const KEYS = ["again", "copy", "newest", "write", "here", "show", "cancel", "check", "either"];
export const wordsOf = (lang) => Object.fromEntries((WORDS[lang] ?? WORDS.en).map((w, i) => [KEYS[i], w]));
