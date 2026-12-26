// Between the page's script (passkeys.js) and the worker. Whose site it is
// the browser tells the worker; what comes from here is only what is asked
{
  const answer = (n, v) => dispatchEvent(new CustomEvent("commonty-passkey-answer", { detail: JSON.stringify({ n, answer: v }) }));
  addEventListener("commonty-passkey", (e) => {
    let m = null;
    try { m = JSON.parse(e.detail); } catch { return; }
    const n = Number(m?.n);
    if (m?.stop === true) { chrome.runtime.sendMessage({ do: "passkey-stop", n }).catch(() => {}); return; }
    const ask = { do: "passkey", n, rp: String(m?.rp), challenge: String(m?.challenge), verify: m?.verify === true, allow: Array.isArray(m?.allow) ? m.allow.slice(0, 64).map(String) : [] };
    // the answer comes later, if there is something to ask; an extension just updated is not there any more
    try { chrome.runtime.sendMessage(ask).then((up) => { if (up !== true) answer(n, null); }, () => answer(n, null)); } catch { answer(n, null); }
  });
  chrome.runtime.onMessage.addListener((m, from) => {
    if (from.id === chrome.runtime.id && !from.tab && m.do === "passkey-answer") answer(m.n, m.answer);
  });
}
