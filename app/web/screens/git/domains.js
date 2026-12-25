// A site's own domains (docs/design/sites.md, A member's own domain): which
// DNS records to make, which of them are seen, and whether the domain works.
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/badge.js";
import "../../kit/button.js";
import "../../kit/codebox.js";
import "../../kit/field.js";
import "../../kit/notice.js";

const note = (text) => el("p", { className: "note", text });
const SOON = 4_000, LATER = 30_000, LONGEST = 20 * 60_000;

// the name in what was typed: an address as a browser shows it, or one with
// letters DNS writes in its own way
export function nameIn(typed) {
  const text = typed.trim();
  try {
    const { hostname } = new URL(/^[a-z]+:\/\//i.test(text) ? text : `https://${text}`);
    return /^[a-z0-9.-]+$/.test(hostname) ? hostname : text;
  } catch { return text; }
}

const works = (d) => d.hosts[0].works;
const done = (d) => d.proof.seen && !d.proof.missing && d.hosts.every((h) => h.works);

function standing(d) {
  if (d.taken) return ["Another member's", "amber", "This domain shows another member's site, and the TXT record of theirs is still in its DNS. Delete that record, and yours counts."];
  if (d.proof.missing && !works(d)) return ["Off", "red", "The TXT record is gone from DNS, so the site does not show here any more. Put it back to go on."];
  if (d.proof.missing) return ["Record gone", "red", "The TXT record is gone from DNS. Put it back within a day, or the site stops showing here."];
  if (works(d)) return ["Works", "green", ""];
  if (d.full) return ["Waits for a place", "amber", "Commonty has no place for another domain now. Yours works once there is one."];
  if (d.proof.seen && d.hosts[0].seen) return ["Getting a certificate", "amber", "The records are right. The certificate usually takes a few minutes."];
  return ["Waiting for DNS", "amber", "Add these records where you manage the domain's DNS. A new record can take minutes to be seen, at times hours."];
}

const record = (type, name, value, seen, why) => el("div", { className: "site-record" },
  el("div", { className: "head" }, el("b", { text: type }), el("c-badge", seen ? { text: "Seen", tone: "green" } : { text: "Not seen yet", tone: "grey" })),
  el("span", { className: "note", text: "Name" }), el("c-codebox", { value: name }),
  el("span", { className: "note", text: "Value" }), el("c-codebox", { value }),
  why ? el("p", { className: "note why", text: why }) : null);

export function domainsCard(p, host, show) {
  const list = el("div", { className: "site-domains-list" });
  const said = el("div", { hidden: true });
  const field = el("c-field", { label: "Domain", placeholder: "example.com" });
  const add = el("c-button", { type: "submit", size: "tiny", label: "Add domain" });
  const form = el("form", { className: "site-form", onsubmit: (e) => { e.preventDefault(); change({ add: nameIn(field.value) }, add); } },
    field, el("div", { className: "buttons" }, add));
  const box = el("section", { className: "card set site-domains", hidden: true }, el("h2", { text: "Your own domain" }), list, form, said);
  const opened = new Set();
  let timer = 0, soon = 0, began = Date.now(), asked = 0, mineOnly = false, last = null;

  // looked at again while something is on its way and the page is open
  function wait() {
    clearTimeout(timer);
    if (!last?.domains.some((d) => !done(d)) || Date.now() - began > LONGEST) return;
    timer = setTimeout(() => {
      if (!box.isConnected) return;
      if (document.hidden) wait(); else look();
    }, soon > 0 ? SOON : LATER);
    soon -= 1;
  }

  function draw() {
    const { open, domains, room } = last;
    box.hidden = !open || (mineOnly && !domains.length);
    form.hidden = mineOnly || !room;
    list.replaceChildren(...(mineOnly ? [note("My hardware only is on, so the site has no public address and shows at no domain.")] : []), ...domains.map(one));
  }

  function one(d) {
    const [word, tone, text] = standing(d);
    const again = el("c-button", { label: "Check now", variant: "secondary", size: "tiny", onclick: () => change({ add: d.domain }, again) });
    const drop = el("c-button", { label: "Remove", variant: "secondary", size: "tiny", onclick: () => confirmPopup({ title: `Remove ${d.domain}?`,
      text: "The site does not show there any more. Its own address stays.", yes: "Remove", onyes: () => change({ remove: d.domain }, drop) }) });
    const alias = d.hosts.some((h) => h.record === "ALIAS");
    // all is well: its records only when asked for
    const records = el("div", { className: "site-records", hidden: done(d) && !opened.has(d.domain) },
      record("TXT", d.proof.name, d.proof.value, d.proof.seen && !d.proof.missing),
      ...d.hosts.map((h) => record(h.record, h.name, h.value, h.seen, h.works ? "" : h.why)),
      alias && !done(d) ? note("An ALIAS record is called ANAME or CNAME flattening by some providers. If yours has none, add the domain with www. instead.") : null,
      note(`Leave all of them in place: without the TXT record the domain stops after a day.${d.looked ? ` Last checked ${show.ago(d.looked)}.` : ""}`));
    const fold = el("c-button", { label: "DNS records", variant: "secondary", size: "tiny", onclick: () => {
      records.hidden = !records.hidden;
      if (records.hidden) opened.delete(d.domain); else opened.add(d.domain);
    } });
    return el("div", { className: "site-domain" },
      el("div", { className: "head" }, el("b", { className: "mono", text: d.domain }), el("c-badge", { text: word, tone }), el("span", { className: "grow" }), done(d) ? fold : mineOnly ? null : again, drop),
      text ? note(text) : null, records);
  }

  // an answer to an older question is not shown over a newer one's
  async function look(wish = {}) {
    const mine = ++asked;
    try {
      const v = await host.data.siteDomains(p.repo, wish);
      if (mine !== asked) return;
      last = v;
      said.hidden = true;
      draw();
    } catch (e) {
      if (mine !== asked) return;
      said.replaceChildren(el("c-notice", { failure: e }));
      said.hidden = box.hidden = false;
      form.hidden = !last || mineOnly || !last.room;
      if (wish.add || wish.remove) throw e;
    } finally { if (mine === asked) wait(); }
  }

  async function change(wish, press) {
    press.disabled = true;
    try {
      [soon, began] = [4, Date.now()];
      await look(wish);
      if (press === add) field.value = "";
      if (wish.remove) host.toast("Domain removed");
    } catch { /* said in the card */ } finally { press.disabled = false; }
  }

  let first = true;
  // the site as it is drawn; asked for once
  return (site) => {
    mineOnly = site.mineOnly;
    if (last) draw();
    if (first) look();
    first = false;
    return box;
  };
}
