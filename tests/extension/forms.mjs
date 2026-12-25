// The shapes of real login pages, written by us (no site's own code): each
// field says in data-want what it must be found as, "kind:role"; a field
// that says nothing must not be found at all. `then` changes the page as
// sites do, and the second reading is held to what is marked by then
const f = (name, html, then) => ({ name, html, then });
const box = (n, want, extra = "") => Array.from({ length: n }, (_, i) => `<input maxlength="1" inputmode="numeric" ${extra} data-want="${want}" aria-label="Digit ${i + 1}">`).join("");

export const forms = [
  // ---- one step ----
  f("plain", `<form><label>User name <input name="username" data-want="login:username"></label><label>Password <input type="password" name="password" data-want="login:password"></label><button>Sign in</button></form>`),
  f("autocomplete said", `<form><input id="a1" autocomplete="username" data-want="login:username"><input id="a2" type="password" autocomplete="current-password" data-want="login:password"><button>Go</button></form>`),
  f("autocomplete off", `<form autocomplete="off"><input name="usr" autocomplete="off" placeholder="E-mail address" data-want="login:username"><input type="password" name="pw" autocomplete="off" data-want="login:password"><button>Log in</button></form>`),
  f("names that say nothing", `<form><input id="x91a" name="f_0" data-want="login:username"><input id="x91b" name="f_1" type="password" data-want="login:password"><button>OK</button></form>`),
  f("no form at all", `<header><input type="search" placeholder="Search"><button>Go</button></header><main><div><div><input type="email" placeholder="Email" data-want="login:username"></div><div><input type="password" placeholder="Password" data-want="login:password"></div><button type="button">Log in</button></div></main>`),
  f("in a table, labels beside", `<form><table><tr><td>Kundennummer</td><td><input name="kd" data-want="login:username"></td></tr><tr><td>Kennwort</td><td><input type="password" name="kw" data-want="login:password"></td></tr></table><input type="submit" value="Anmelden"></form>`),
  f("password shown by its eye", `<form><input type="email" name="email" data-want="login:username"><input type="text" name="password" id="password" data-want="login:password"><button type="button" aria-label="Hide password"></button><button type="submit">Log in</button></form>`),
  f("phone as the name", `<form><input type="tel" name="phone" placeholder="Phone number" data-want="login:username"><input type="password" data-want="login:password"><button>Log in</button></form>`),
  f("remember me and a company", `<form><label>Workspace <input name="tenant"></label><label>User name <input name="user" data-want="login:username"></label><label>Password <input type="password" data-want="login:password"></label><label><input type="checkbox"> Remember me</label><button>Sign in</button></form>`),
  f("with a code on the same page", `<form><input name="login" data-want="login:username"><input type="password" name="password" data-want="login:password"><input name="otp" maxlength="6" inputmode="numeric" placeholder="Two-factor code" data-want="login:code"><button>Sign in</button></form>`),
  f("sign in beside sign up", `<form id="in"><input name="email" type="email" data-want="login:username"><input name="password" type="password" data-want="login:password"><button>Log in</button></form><form id="up"><input name="email" type="email" data-want="signup:username"><input name="password" type="password" autocomplete="new-password" data-want="signup:newPassword"><button>Create account</button></form>`),
  f("traps for robots", `<form><input name="website" style="position:absolute;left:-9999px"><input name="email_confirm" style="opacity:0"><input name="fax" style="display:none"><input name="user" data-want="login:username"><input type="password" name="old_password" style="visibility:hidden"><input type="password" name="password" data-want="login:password"><button>Sign in</button></form>`),
  f("unlock with a password alone", `<form><label>Password <input type="password" name="unlock" data-want="login:password"></label><button>Unlock</button></form>`),
  // ---- other languages ----
  f("French", `<form><label>Identifiant <input name="ident" data-want="login:username"></label><label>Mot de passe <input type="password" data-want="login:password"></label><button>Se connecter</button></form>`),
  f("Spanish, first step", `<form><label>Correo electrónico <input name="c" data-want="name:username"></label><button>Siguiente</button></form>`),
  f("Japanese", `<form><label>ユーザーID<input name="uid" data-want="login:username"></label><label>パスワード<input type="password" data-want="login:password"></label><button>ログイン</button></form>`),
  f("Russian", `<form><label>Логин <input name="l" data-want="login:username"></label><label>Пароль <input type="password" data-want="login:password"></label><button>Войти</button></form>`),
  // ---- two steps ----
  f("first step", `<form><label>Email or phone <input type="email" name="identifier" autocomplete="username webauthn" data-want="name:username"></label><button>Next</button></form>`),
  f("second step, the name shown not typed", `<form><input type="email" name="identifier" value="ana@example.com" style="display:none" autocomplete="username"><div>ana@example.com</div><input type="password" name="Passwd" autocomplete="current-password" data-want="login:password"><button>Next</button></form>`),
  f("two steps on a page that changes", `<main id="app"><div><input type="email" name="email" placeholder="Work email" data-want="name:username"><button type="button">Continue</button></div></main>`,
    () => { document.querySelector("#app").innerHTML = `<div><input type="email" name="email" value="a@b.example" disabled><input type="password" placeholder="Password" data-want="login:password"><button type="button">Continue</button></div>`; }),
  f("password revealed in place", `<form><input name="username" autocomplete="username" data-want="name:username"><div id="p" style="display:none"><input type="password" name="password"></div><button>Continue</button></form>`,
    () => { document.querySelector("#p").style.display = ""; document.querySelector("[name=password]").dataset.want = "login:password"; document.querySelector("[name=username]").dataset.want = "login:username"; }),
  f("a dialog put in later", `<main><h1>Shop</h1><button type="button">Sign in</button></main>`,
    () => { const d = document.createElement("dialog"); d.innerHTML = `<input name="email" type="email" data-want="login:username"><input type="password" data-want="login:password"><button>Sign in</button>`; document.body.append(d); d.showModal(); }),
  // ---- shadow roots and frames ----
  f("one shadow root", `<x-login></x-login>`,
    () => { document.querySelector("x-login").attachShadow({ mode: "open" }).innerHTML = `<form><label for="u">Username</label><input id="u" data-want="login:username"><label for="p">Password</label><input id="p" type="password" data-want="login:password"><button>Sign in</button></form>`; }),
  f("each field in a shadow root of its own", `<form><x-field kind="user"></x-field><x-field kind="pass"></x-field><button>Sign in</button></form>`,
    () => { for (const x of document.querySelectorAll("x-field")) x.attachShadow({ mode: "open" }).innerHTML = x.getAttribute("kind") === "user" ? `<input name="username" data-want="login:username">` : `<input type="password" name="password" data-want="login:password">`; }),
  f("in a frame", `<h1>Bank</h1><iframe srcdoc='<form><input name="username" data-want="login:username"><input type="password" data-want="login:password"><button>Log in</button></form>' width="400" height="200"></iframe>`),
  f("a card's parts in a frame each", `<iframe srcdoc='<input autocomplete="cc-number" aria-label="Card number" data-want="card:cardNumber">' width="300" height="60"></iframe><iframe srcdoc='<input autocomplete="cc-exp" placeholder="MM / YY" data-want="card:expiry">' width="300" height="60"></iframe><iframe srcdoc='<input autocomplete="cc-csc" placeholder="CVC" data-want="card:cardCode">' width="300" height="60"></iframe>`),
  // ---- codes ----
  f("a code in one field", `<form><p>Enter the code from your app</p><label>Verification code <input name="code" inputmode="numeric" maxlength="6" data-want="code:code"></label><button>Verify</button></form>`),
  f("a code said by autocomplete", `<form><input autocomplete="one-time-code" data-want="code:code"><button>Continue</button></form>`),
  f("a code split in six", `<form><fieldset><legend>Enter code</legend>${box(6, "code:code")}</fieldset><button>Verify</button></form>`),
  f("a code split in six, no form, password dots", `<div><p>We sent you a code</p><div>${box(6, "code:code", 'type="password"')}</div><button type="button">Verify</button></div>`),
  f("a code and trust this device", `<form><input type="tel" name="totpPin" aria-label="Enter code" maxlength="6" data-want="code:code"><label><input type="checkbox"> Do not ask again on this device</label><button>Next</button></form>`),
  f("codes that are not codes", `<form><label>Promo code <input name="promo"></label><button>Apply</button></form><form><label>Zip code <input name="zip" maxlength="5" inputmode="numeric"></label><button>Find a shop</button></form>`),
  // ---- new accounts and new passwords ----
  f("sign up, password twice", `<form><input type="email" name="email" data-want="signup:username"><input type="password" name="password" data-want="signup:newPassword"><input type="password" name="password_confirmation" data-want="signup:again"><button>Sign up</button></form>`),
  f("sign up with a user name and an email", `<form><label>Username <input name="username" data-want="signup:username"></label><label>Email <input type="email" name="email" data-want="signup:email"></label><label>Password <input type="password" name="password" data-want="signup:newPassword"></label><button>Create account</button></form>`),
  f("sign up with details", `<form><label>First name <input name="fname" data-want="address:given"></label><label>Last name <input name="lname" data-want="address:family"></label><label>Email <input type="email" name="email" data-want="signup:username"></label><label>Password <input type="password" name="pw" data-want="signup:newPassword"></label><button>Join</button></form>`),
  f("change a password", `<form><label>Current password <input type="password" name="cur" data-want="change:password"></label><label>New password <input type="password" name="new1" data-want="change:newPassword"></label><label>Repeat new password <input type="password" name="new2" data-want="change:again"></label><button>Change password</button></form>`),
  f("change, new once", `<form><input type="password" autocomplete="current-password" data-want="change:password"><input type="password" autocomplete="new-password" data-want="change:newPassword"><button>Save</button></form>`),
  f("reset by a link", `<form><label>New password <input type="password" name="p1" data-want="change:newPassword"></label><label>Confirm password <input type="password" name="p2" data-want="change:again"></label><button>Reset password</button></form>`),
  // ---- cards and addresses ----
  f("a card", `<form><label>Name on card <input name="ccname" data-want="card:cardName"></label><label>Card number <input name="cardnumber" inputmode="numeric" data-want="card:cardNumber"></label><label>Expiry <input name="exp-date" placeholder="MM/YY" data-want="card:expiry"></label><label>CVC <input name="cvc" maxlength="4" data-want="card:cardCode"></label><button>Pay</button></form>`),
  f("a card with lists for its date", `<form><label>Kartennummer <input name="nr" data-want="card:cardNumber"></label><label>Gültig bis Monat <select name="exp_month" data-want="card:expiryMonth"><option>01</option></select></label><label>Gültig bis Jahr <select name="exp_year" data-want="card:expiryYear"><option>2030</option></select></label><label>Prüfziffer <input type="password" name="pz" maxlength="3" data-want="card:cardCode"></label><button>Bezahlen</button></form>`),
  f("an address", `<form><input autocomplete="given-name" data-want="address:given"><input autocomplete="family-name" data-want="address:family"><input autocomplete="address-line1" data-want="address:line1"><input autocomplete="postal-code" data-want="address:postcode"><input autocomplete="address-level2" data-want="address:city"><select autocomplete="country" data-want="address:country"><option>US</option></select><button>Continue</button></form>`),
  f("an address by its words", `<form><label>Straße <input name="s" data-want="address:line1"></label><label>PLZ <input name="p" data-want="address:postcode"></label><label>Ort <input name="o" data-want="address:city"></label><button>Weiter</button></form>`),
  // ---- nothing to fill ----
  f("a search", `<form role="search"><input name="q" aria-label="Search"><button>Search</button></form>`),
  f("a newsletter", `<form><label>Get our news <input type="email" name="email" placeholder="Your email"></label><button>Subscribe</button></form>`),
  f("a comment", `<form><label>Name <input name="author"></label><label>Email <input name="email" type="email"></label><label>Website <input name="url" type="url"></label><textarea name="comment" aria-label="Comment"></textarea><button>Post comment</button></form>`),
  f("a login hidden until asked for", `<div style="opacity:0;pointer-events:none"><form><input name="username"><input type="password" name="password"><button>Sign in</button></form></div><p>Welcome</p>`),
  f("a table of settings", `<form><label>Display name <input name="display"></label><label>Time zone <select><option>UTC</option></select></label><button>Save</button></form>`),
];
