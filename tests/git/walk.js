// A visitor who knows only git.commonty.org: from the front page, by clicks
// alone, to a clone command, a diff, a conversation, a release's file, and
// the way to a pull request. site.py puts this on the page for /?walk; how
// far it came is left on <html data-walk>
const html = document.documentElement;
const until = async (what, find) => {
  for (let i = 0; i < 200; i++) {
    const got = find();
    if (got) return got;
    await new Promise((r) => setTimeout(r, 20));
  }
  throw new Error(`never saw ${what}`);
};
const see = (selector, words = "") => until(`${selector} ${words}`, () => [...document.querySelectorAll(selector)].find((e) => e.textContent.includes(words) && e.getClientRects().length));
const click = async (selector, words) => { html.dataset.walk = `at ${selector} ${words}`; (await see(selector, words)).click(); };

try {
  await see(".few .stars", "1,200");
  await click(".head a", "All by stars");
  await see(".orders [aria-current]", "Most stars");
  if (!(await see(".repo-row", "")).textContent.includes("ann/recipes")) throw new Error("the most starred is not first");
  await click("a.rname", "david/commonty");
  await see(".about code", "git clone https://git.commonty.org/david/commonty.git");
  const zip = await see(".about a", "Download zip");
  if (new URL(zip.href).pathname !== "/david/commonty/archive/main.zip") throw new Error(`the archive is at ${zip.href}`);

  await click(".tools button", "Star");
  await see(".c-popup.need", "Stars are public");
  await click(".c-popup-x", "");

  await click("[role=tab]", "Pull requests");
  await click("a", "Say something");
  await see("c-diff", "<i>hello</i>");
  await see(".review", "Approved");
  await see(".checks", "Passed");
  await see("code", "git fetch");
  await click("button", "Comment or review");
  await see(".c-popup.need", "then #2.");
  await click(".c-popup-x", "");

  await click("[role=tab]", "Issues");
  await click("a", "It says <b>nothing</b>");
  await see(".tcomment", "Here too");

  await click("[role=tab]", "Releases");
  const file = await see(".asset a", "box.img");
  if (new URL(file.href).pathname !== "/david/commonty/releases/download/v1.0/box.img") throw new Error(`the file is at ${file.href}`);
  if ((await (await fetch(file.href)).text()) !== "the image") throw new Error("the release's file is not there");

  for (const [tab, there] of [["Tags", "v1.0"], ["Contributors", "3 commits"], ["Commits", "Accounts design"], ["Branches", "email"]]) {
    await click("[role=tab]", tab);
    await see(".repo-main", there);
  }

  await click("[role=tab]", "Code");
  await click(".about button", "New pull request");
  await see(".c-popup.need", "Search for david/commonty");
  await see(".c-popup.need a", "Get the app");
  await click(".c-popup-x", "");
  await click("c-header .home", "");
  await see(".hero", "Find code");
  html.dataset.walk = "done";
} catch (e) {
  html.dataset.walk = `${html.dataset.walk}: ${e.message}`;
}
