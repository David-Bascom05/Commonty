// What the fields of a page are for (docs/design/extension.md, The finder).
// A pure function: it is given a description of the fields (read.js makes
// one from a page) and says which are a user name, a password, a code, a
// card or an address. It touches no page, keeps nothing and asks nothing.
//
// find(fields) -> [{ kind, group, fields: { role: [id, ...] } }]
//   kind: login, name (the first step of two), signup, change, code, card, address
//   a role with several ids: a code in boxes, one digit each
// A field: { id, group, tag, type, name, auto, label, hint, mode, max, shown,
// off, buttons } (read.js says what each is). In document order

{
const words = (s) => new RegExp(s, "iu");

// Words of the page's own language beside the field; each list is ours, by
// hand. Short words stand alone (\b), so "pin" is not found in "shipping"
const W = {
  user: words("user.?name|user.?id|login.?(id|name)|\\blogin\\b|\\buser\\b|account.?(name|id|number)|member.?(id|number)|customer.?(id|number)|benutzer|anmeldename|kennung|kundennummer|identifiant|utilisateur|usuario|utente|utilizador|gebruikers|käyttäjä|användar|uživatel|użytkownik|пользовател|логин|ユーザー|用户名|帳號|账号|아이디"),
  email: words("بريد|ایمیل|ईमेल|e.?posta|אימייל|דוא.?ל|ηλεκτρονικ|อีเมล|e.?mail|courriel|correo|почт|メール|邮箱|電子郵件|이메일"),
  phone: words("phone|mobile|\\btel\\b|telefon|téléphone|teléfono|cellulare|電話|手机"),
  password: words("كلمة.{0,2}(المرور|السر)|رمز عبور|पासवर्ड|parola|şifre|סיסמה|סיסמא|κωδικός|รหัสผ่าน|mật.?khẩu|kata.?sandi|salasana|adgangskode|passord|jelszó|pass.?(word|wort|phrase|code)|\\bpwd\\b|\\bpass\\b|kennwort|mot.?de.?passe|contraseña|senha|wachtwoord|lösenord|heslo|hasło|пароль|パスワード|密码|密碼|비밀번호"),
  fresh: words("\\bnew|create|choose|\\bset\\b|neues|nouveau|nueva|nuova|nova|nieuw|новый|新しい|新密码"),
  again: words("confirm|repeat|re.?(type|enter)|again|verify.?pass|wiederhol|bestätig|confirme[rz]|répét|repet|conferma|herhaal|повтор|確認|确认"),
  old: words("current|\\bold\\b|existing|aktuelles|altes|actuel|actual|attuale|huidig|текущ|現在|当前"),
  code: words("one.?time|\\botp\\b|\\btotp\\b|\\b2fa\\b|\\bmfa\\b|two.?factor|two.?step|authenticat(or|ion).?code|verification.?code|security.?code.{0,24}(sent|app|sms|text)|(login|sign.?in|access|sms|digit).?code|passcode|bestätigungscode|einmal|code.?de.?(vérification|sécurité)|código.?de.?verificación|codice.?di.?verifica|verificatiecode|код|認証コード|验证码|인증번호"),
  bareCode: words("\\bcode\\b|\\bpin\\b|\\btoken\\b"),
  pays: words("\\bcv[cvn]2?\\b|\\bcsc\\b|\\bcard|\\bpay|\\bbuy|\\border\\b|checkout|purchase|karte|zahl|carte|payer|tarjeta|pagar"),
  proves: words("verif|confirm|bestätig|sign.?in|log.?in|continue|\\bnext\\b|submit"),
  notCode: words("post.?(al|leit)|\\bzip\\b|plz|promo|coupon|discount|voucher|gift|referral|invit|country|area.?code|gutschein|captcha|\\bsort.?code|swift|\\bbic\\b"),
  notUser: words("search|suche|recherche|buscar|cerca|captcha|coupon|promo|voucher|newsletter|subscribe|comment|message|subject|\\burl\\b|website"),
  search: words("^\\s*(search|suche|recherche|buscar|cerca|go)\\s*$|^q(uery)?$"),
  signin: words("تسجيل.الدخول|دخول|ورود|लॉग.?इन|साइन.?इन|giriş|oturum.aç|כניסה|התחבר|σύνδεση|เข้าสู่ระบบ|đăng.?nhập|masuk|zaloguj|přihlásit|logga.in|log.ind|logg.inn|kirjaudu|bejelentkez|увійти|sign.?in|log.?[io]n|anmelden|einloggen|(se.)?connecte|connexion|iniciar.?sesi|entrar|acced|accedi|inloggen|войти|ログイン|登录|登入|로그인"),
  signup: words("إنشاء.?حساب|kaydol|üye.ol|הרשמה|εγγραφή|đăng.?ký|daftar|zarejestruj|registrovat|skapa.?konto|opret|opprett|rekisteröi|regisztr|sign.?up|register|create.{0,12}account|join|get.?started|registrieren|konto.?(erstellen|anlegen)|inscri|s'inscrire|crear.{0,8}cuenta|registr|criar.?conta|зарегистр|登録|注册|가입"),
  change: words("change|update|save|reset|ändern|speichern|modifier|enregistrer|cambiar|guardar|cambia|salva|wijzig|изменить|変更|修改"),
  next: words("^\\s*(التالي|متابعة|بعدی|आगे|devam|ileri|הבא|המשך|επόμενο|συνέχεια|ถัดไป|tiếp|lanjut|berikutnya|dalej|další|pokračovat|nästa|fortsätt|næste|fortsæt|neste|fortsett|seuraava|jatka|tovább|далі|next|continue|weiter|suivant|continuer|siguiente|continuar|avanti|continua|volgende|verder|далее|次へ|下一步|다음)"),
  mailing: words("subscribe|newsletter|notify.?me|keep.?me.?(posted|updated)|abonnieren|s'abonner|suscri|iscriviti|waitlist|send.?me"),
  cardNumber: words("card.?(number|no\\b|num)|\\bcc.?(num|number|no)\\b|\\bpan\\b|kartennummer|num[ée]ro.?de.?(la.?)?carte|número.?de.?(la.?)?tarjeta|numero.?(della.?)?carta|kaartnummer|カード番号|卡号"),
  cardCode: words("\\bcv[cvn]2?\\b|\\bcsc\\b|\\bcid\\b|card.?(verification|security|code)|security.?code|prüf(ziffer|nummer)|cryptogramme|código.?de.?seguridad|セキュリティコード|安全码"),
  cardName: words("name.?on.?(the.?)?card|card.?holder|karteninhaber|titulaire|titular|intestatario|kaarthouder"),
  expiry: words("expir|\\bexp\\b|valid.?(thru|until|to)|gültig|\\bmm\\s*/\\s*(yy|aa|jj)|caducidad|scadenza|vervaldatum|有効期限|有效期"),
  month: words("month|\\bmm\\b|monat|mois|\\bmes\\b|mese|maand"),
  year: words("year|\\byy(yy)?\\b|jahr|ann[ée]e|\\baño\\b|\\banno\\b|\\bjaar\\b"),
};

const ADDRESS = [
  ["given", words("first.?name|given.?name|fname|vorname|prénom|\\bnombre\\b|voornaam")],
  ["family", words("last.?name|family.?name|surname|lname|nachname|nom.?de.?famille|apellido|cognome|achternaam")],
  ["fullName", words("full.?name|your.?name|^name$|\\bname\\b.{0,3}$")],
  ["company", words("company|organi[sz]ation|firma|entreprise|empresa|azienda|bedrijf")],
  ["line2", words("address.?(line.?)?2|apartment|\\bapt\\b|\\bsuite\\b|adresszusatz|complément")],
  ["line1", words("address.?(line.?)?1|street|\\baddress\\b|straße|strasse|\\badresse\\b|dirección|indirizzo|\\badres\\b|\\brue\\b")],
  ["postcode", words("post.?(al|code)|\\bzip\\b|\\bplz\\b|postleitzahl|code.?postal|código.?postal|\\bcap\\b")],
  ["city", words("\\bcity\\b|\\btown\\b|suburb|\\bstadt\\b|\\bort\\b|\\bville\\b|ciudad|città|\\bplaats\\b")],
  ["region", words("\\bstate\\b|province|region|county|bundesland|provincia")],
  ["country", words("country|\\bland\\b|\\bpays\\b|\\bpaís\\b|\\bpaese\\b")],
  ["phone", W.phone],
  ["email", W.email],
];

// what a site says itself, in autocomplete: believed before any word
const SAID = {
  "username": "username", "current-password": "password", "new-password": "newPassword", "one-time-code": "code",
  "cc-name": "cardName", "cc-number": "cardNumber", "cc-csc": "cardCode", "cc-exp": "expiry", "cc-exp-month": "expiryMonth", "cc-exp-year": "expiryYear",
  "given-name": "given", "family-name": "family", "name": "fullName", "organization": "company", "street-address": "line1", "address-line1": "line1",
  "address-line2": "line2", "postal-code": "postcode", "address-level2": "city", "address-level1": "region", "country": "country", "country-name": "country",
  "tel": "phone", "tel-national": "phone", "email": "email",
};
const TEXT = new Set(["text", "email", "tel", "number", "password", "url", "search", "month", ""]);
const CARD = ["cardNumber", "cardName", "cardCode", "expiry", "expiryMonth", "expiryYear"];
const PERSON = new Set(ADDRESS.map(([role]) => role));

// one field by itself: { role, sure }. `sure` 3: the site says so; 2: its
// words do; 1: only its kind does
function alone(f) {
  const said = f.auto.split(/\s+/).map((t) => SAID[t]).find(Boolean);
  const all = `${f.name} ${f.label} ${f.hint}`.replace(/([a-z])([A-Z])/g, "$1 $2").replace(/[_\-.[\]]+/g, " ");
  const secret = f.type === "password";
  if (!secret && (f.type === "search" || W.search.test(f.name) || W.search.test(f.hint))) return { role: "other", sure: 2, all };
  if (said) {
    // a site that calls its password field a user name means neither
    if (secret && !["password", "newPassword", "code", "cardCode", "cardNumber"].includes(said)) return { role: "password", sure: 1, all };
    return { role: said, sure: 3, all };
  }
  const small = f.max > 0 && f.max <= 8;
  if (W.cardNumber.test(all)) return { role: "cardNumber", sure: 2, all };
  if (W.cardName.test(all)) return { role: "cardName", sure: 2, all };
  // the words of a code sent by message come before a card's "security code"
  if (W.code.test(all) && !W.notCode.test(all) && !(secret && W.password.test(all) && !small)) return { role: "code", sure: 2, all };
  if (W.cardCode.test(all) && (small || !secret)) return { role: "cardCode", sure: 2, all };
  if (W.expiry.test(all)) return { role: W.month.test(all) && !W.year.test(all) ? "expiryMonth" : W.year.test(all) && !W.month.test(all) ? "expiryYear" : "expiry", sure: 2, all };
  if (secret) return { role: "password", sure: W.password.test(all) ? 2 : 1, all };
  if (f.tag === "select") {
    const a = ADDRESS.find(([role, re]) => (role === "country" || role === "region") && re.test(all));
    return a ? { role: a[0], sure: 2, all } : { role: "other", sure: 1, all };
  }
  if (!TEXT.has(f.type)) return { role: "other", sure: 1, all };
  // shown as it is typed: the eye beside it was pressed
  if (W.password.test(all) && !W.user.test(all)) return { role: "password", sure: 2, all };
  if (W.notCode.test(all) && !ADDRESS.some(([, re]) => re.test(all))) return { role: "other", sure: 2, all };
  if (small && (f.mode === "numeric" || f.type === "tel" || f.type === "number") && W.bareCode.test(all) && !W.notCode.test(all)) return { role: "code", sure: 1, all };
  if (W.notUser.test(all)) return { role: "other", sure: 2, all };
  if (f.type === "email" || W.email.test(all)) return { role: "email", sure: 2, all };
  if (W.user.test(all)) return { role: "username", sure: 2, all };
  const a = ADDRESS.find(([, re]) => re.test(all));
  if (a) return { role: a[0], sure: 2, all };
  return { role: "text", sure: 0, all };
}

// a code typed in boxes: four to eight fields in a row, each one character
function boxes(group) {
  const out = [];
  let run = [];
  const end = () => { if (run.length >= 4 && run.length <= 8) out.push(run); run = []; };
  for (const f of group) {
    if (f.max === 1 && f.tag === "input" && TEXT.has(f.type)) run.push(f);
    else end();
  }
  end();
  return out;
}

function one(group) {
  const usable = group.filter((f) => f.shown && !f.off);
  const split = boxes(usable);
  const inBoxes = new Set(split.flat().map((f) => f.id));
  const known = usable.filter((f) => !inBoxes.has(f.id)).map((f) => ({ f, ...alone(f) }));
  const buttons = group[0]?.buttons ?? "";
  // "Security code" is a card's three or four digits, or a code that was sent:
  // that where the field has room for more, or stands alone before a "Verify"
  const [lone, ...rest] = known.filter((k) => CARD.includes(k.role));
  if (lone?.role === "cardCode" && lone.sure === 2 && !rest.length && !W.pays.test(`${lone.all} ${buttons}`)
    && (lone.f.max > 4 && lone.f.max <= 8 || lone.f.max <= 0 && known.length === 1 && W.proves.test(buttons))) lone.role = "code";
  const by = (role) => known.filter((k) => k.role === role);
  const ids = (list) => list.map((k) => k.f.id);
  const out = [];
  const put = (kind, roles) => {
    const fields = Object.fromEntries(Object.entries(roles).filter(([, v]) => v.length));
    if (Object.keys(fields).length) out.push({ kind, group: group[0].group, fields });
  };

  // a card: its number, or two of its other parts (a payment page that
  // keeps each part in a frame of its own shows one at a time)
  const cardParts = CARD.filter((r) => by(r).length);
  const isCard = by("cardNumber").length > 0 || cardParts.length >= 2 || (cardParts.length === 1 && known.length === 1 && by(cardParts[0])[0].sure === 3);
  if (isCard) put("card", Object.fromEntries(CARD.map((r) => [r, ids(by(r)).slice(0, 1)])));

  const secrets = [...known.filter((k) => k.role === "password" || k.role === "newPassword")];
  const codes = split.length ? [split[0].map((f) => f.id)] : by("code").map((k) => [k.f.id]);
  const persons = known.filter((k) => PERSON.has(k.role) && k.role !== "email" && k.role !== "phone");
  const wantsUp = W.signup.test(buttons) && !W.signin.test(buttons);

  if (secrets.length) {
    const isNew = (k) => k.role === "newPassword" || (k.role === "password" && k.sure < 3 && (W.fresh.test(k.all) || W.again.test(k.all)));
    // some call the password of a sign-in a new one, to keep it from being
    // filled: what its button and its words say counts
    const signsIn = (k) => W.signin.test(buttons) && !W.signup.test(buttons) && !W.change.test(buttons) && !W.fresh.test(k.all) && !W.again.test(k.all);
    const isOld = (k) => (k.role === "password" && k.sure === 3) || (!isNew(k) && W.old.test(k.all));
    let old = [], fresh = [];
    if (secrets.length === 1) {
      if ((isNew(secrets[0]) && !(persons.length === 0 && signsIn(secrets[0]))) || (!isOld(secrets[0]) && (wantsUp || persons.length >= 2))) fresh = secrets;
      else old = secrets;
    } else if (secrets.length === 2) {
      const [a, b] = secrets;
      if (isOld(a) && !isOld(b)) { old = [a]; fresh = [b]; }
      else if (!isNew(a) && isNew(b) && !W.again.test(b.all)) { old = [a]; fresh = [b]; }
      else fresh = [a, b];
    } else { old = secrets.slice(0, 1); fresh = secrets.slice(1, 3); }

    // the user name: said by the site, else by its words, else the text
    // field just before the first password
    const first = known.indexOf(secrets[0]);
    const before = known.slice(0, first).reverse();
    const user = known.find((k) => k.role === "username" && k.sure === 3)
      ?? before.find((k) => k.role === "username") ?? before.find((k) => k.role === "email")
      ?? known.find((k) => k.role === "username" || k.role === "email")
      ?? before.find((k) => k.role === "phone") ?? before.find((k) => k.role === "text");
    const username = user ? [user.f.id] : [];
    const email = fresh.length && !old.length ? ids(by("email")).filter((id) => !username.includes(id)).slice(0, 1) : [];
    if (old.length && fresh.length) put("change", { username, password: ids(old), newPassword: ids(fresh.slice(0, 1)), again: ids(fresh.slice(1, 2)) });
    else if (fresh.length) put(username.length || !W.change.test(buttons) ? "signup" : "change", { username, email, newPassword: ids(fresh.slice(0, 1)), again: ids(fresh.slice(1, 2)) });
    else put("login", { username, password: ids(old), code: codes[0] ?? [] });
    if (codes.length && !old.length) put("code", { code: codes[0] });
  } else if (codes.length && !isCard) {
    put("code", { code: codes[0] });
  } else if (!isCard) {
    // the first step of two: one name, and a page that is about signing in
    const user = by("username").sort((a, b) => b.sure - a.sure)[0] ?? by("email")[0] ?? by("phone")[0];
    const typed = known.filter((k) => k.role !== "other");
    const webauthn = usable.some((f) => /\bwebauthn\b/.test(f.auto));
    if (user && typed.length <= 2 && !persons.length && !W.mailing.test(`${buttons} ${user.all}`)
      && (webauthn || (user.role === "username" && user.sure === 3) || W.signin.test(buttons) || W.next.test(buttons))) {
      put(wantsUp ? "signup" : "name", { username: [user.f.id] });
    }
  }

  // an address or a person's details: three parts at least, beside a card or
  // a new account too
  const taken = new Set(out.flatMap((g) => Object.values(g.fields).flat()));
  const parts = known.filter((k) => PERSON.has(k.role) && !taken.has(k.f.id));
  if (parts.length >= 3 || (parts.length >= 2 && out.some((g) => g.kind === "signup"))) {
    const roles = {};
    for (const k of parts) roles[k.role] ??= [k.f.id];
    put("address", roles);
  }
  return out;
}

function find(fields) {
  const groups = new Map();
  for (const f of fields) {
    if (!groups.has(f.group)) groups.set(f.group, []);
    groups.get(f.group).push(f);
  }
  return [...groups.values()].flatMap(one);
}
// Whether a button's words are those that send a login or go to its next
// step, and not another way in ("Sign in with ...")
const OTHER = words("google|apple|facebook|microsoft|github|linkedin|\\bsso\\b|passkey|single.?sign|(sign.?in|log.?in|continue).{0,3}with|magic|qr|e.?mail.{0,12}(link|code)|forgot|vergessen|oublié|olvid");
const sends = (s) => (W.signin.test(s) || W.next.test(s)) && !OTHER.test(s);
globalThis.commonty = { ...globalThis.commonty, find, sends };
}
