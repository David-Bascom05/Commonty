// A repository's site (docs/design/sites.md): set up from what the repository
// is, then what is live, what can be gone back to and who holds it.
"use strict";

import { el, link } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/badge.js";
import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/notice.js";
import "../../kit/toggle.js";
import { followLog, logOf } from "./ci.js";
import { domainsCard } from "./domains.js";

export function siteData(call, k, at, me) {
  const key = (r) => at(me(), r, "site");
  return {
    site: (r) => k.read(key(r), () => call({ do: "site", repo: r })),
    openDeployment: (r, id) => call({ do: "site", repo: r, open: id }),
    // the public address in the person's browser: the app makes it
    visitSite: (r, pull) => call({ do: "site", repo: r, visit: pull ? { pull } : {} }),
    siteVisits: (r) => call({ do: "site", repo: r, visits: true }),
    siteDomains: (r, wish) => call({ do: "site", repo: r, domains: wish }),
    // answered with the site as it is after it
    changeSite: (r, change) => call({ do: "site", repo: r, change }).then((v) => { k.put(key(r), v); return v; }),
  };
}

// a button that is off while what it asked for is on its way
const asks = (label, ask, host, variant = "secondary") => {
  const b = button(label, () => {
    b.disabled = true;
    ask().catch(host.fail).finally(() => { b.disabled = false; });
  }, variant);
  return b;
};

// a pull request's preview, beside its checks: nothing without a site
export function previewSide(p, host, t, show) {
  const box = el("section", { className: "card tside site-preview", hidden: true }, el("h2", { text: "Site preview" }));
  const draw = ({ site, domain }) => {
    if (!site) return;
    const head = (t.revisions ?? []).at(-1)?.head;
    const its = site.deployments.filter((d) => d.pull === t.number).sort((a, b) => b.built - a.built);
    const d = its.find((x) => x.commit === head) ?? its[0];
    const over = t.state !== "open";
    const run = head && site.refused?.[head];
    const says = t.headRepo ? "A pull request from a fork gets no preview: it would stand at your site's address."
      : over ? "It ended with the pull request."
        : d && d.commit === head ? ""
          : run ? "The build passed but could not be deployed. The end of its log says why."
            : d ? "Of an earlier revision. The newest is not built yet, or its build failed." : "There is one once the site's build has passed.";
    box.hidden = false;
    const address = `pr-${t.number}--${site.label}.${domain}`;
    const anyone = site.openPreviews && !site.mineOnly;
    const reach = () => (anyone ? asks("Visit", () => host.data.visitSite(p.repo, t.number), host) : asks("Open", () => host.data.openDeployment(p.repo, d.id), host));
    box.append(...[says ? el("span", { className: "note", text: says }) : null,
      ...(run && !over ? logOf(p, host, run) : []),
      ...(d && !over ? [el("span", { className: "by" }, show.commit(d.commit), el("span", { text: show.ago(d.built) })),
        anyone ? el("span", { className: "with-copy" }, el("span", { className: "mono address", text: address }), show.copy(`https://${address}`, "Copy the address")) : el("span", { className: "note", text: "Only you can open it." }), reach()] : [])].filter(Boolean));
  };
  host.data.site(p.repo).then(draw).catch(() => {}); // the pull request stands without it, and the Site tab says why
  return box;
}

const size = (b) => (b < 1e6 ? `${Math.max(1, Math.round(b / 1e3))} KB` : `${(b / 1e6).toFixed(1)} MB`);
const note = (text) => el("p", { className: "note", text });
const button = (label, onclick, variant = "secondary") => el("c-button", { label, onclick, variant, size: "tiny" });
const nothing = (title) => el("c-empty", { title, quiet: true });
const card = (title, ...rest) => el("section", { className: "card set" }, el("h2", { text: title }), ...rest);

export function sitePage(p, host, main, show) {
  const domains = domainsCard(p, host, show);
  // read once a page, behind it: boxes that are away answer late
  const visits = el("section", { className: "card set site-visits", hidden: true });
  const drawVisits = (n) => {
    const number = (count, when) => el("div", { className: "site-number" }, el("b", { text: count.toLocaleString() }), el("span", { className: "note", text: when }));
    visits.replaceChildren(el("h2", { text: "Pages opened" }), el("div", { className: "site-numbers" }, number(n.today, "today"), number(n.week, "in 7 days"), number(n.month, "in 30 days")),
      ...(n.away ? [note(`${n.away} ${n.away === 1 ? "box" : "boxes"} did not answer, so there may be more.`)] : []));
    visits.hidden = false;
  };
  let asked = false;
  const readVisits = ({ site }) => {
    if (asked || site.mineOnly || !site.deployments.some((d) => d.live)) return;
    asked = true;
    host.data.siteVisits(p.repo).then(drawVisits).catch((e) => { visits.replaceChildren(el("c-notice", { failure: e })); visits.hidden = false; });
  };
  const draw = (v) => { if (v.site) readVisits(v); main.replaceChildren(...(v.site ? theSite(v) : [setUp(v)])); };
  const change = async (what, said) => {
    try { draw(await host.data.changeSite(p.repo, what)); host.toast(said); }
    catch (e) { host.fail(e); throw e; }
  };

  function setUp(v) {
    const { plan } = v;
    if (plan.needsServer) {
      if (v.servers) return card("This repository needs one more part", note(`${plan.framework} makes a server that can run here only with its Node adapter: ${plan.needsServer} and push.`));
      return card("This repository needs a server", note(`${plan.framework} makes pages when they are asked for. A site here is only files for now. To make it files, ${plan.needsServer} and push.`));
    }
    const input = (label, value, placeholder) => {
      const f = el("c-field", { label, placeholder });
      f.value = value ?? "";
      return f;
    };
    const address = el("span", { className: "note mono" });
    const name = input("Name", v.name);
    const drawAddress = () => { address.textContent = `${name.value.trim() || "name"}--${p.owner}.${v.domain}`; };
    name.addEventListener("input", drawAddress);
    drawAddress();
    const install = input("Install", plan.install, "nothing to install");
    const build = input("Build", plan.build, "nothing to build");
    const output = input("Folder with the built files", plan.output);
    const start = input("Start command", plan.start, "files alone, no server");
    const folder = input("Folder in the repository", plan.folder, "the whole repository");
    const about = note("");
    let framework;
    const drawAbout = (found) => {
      framework = found.framework;
      about.textContent = found.framework ? `${found.framework} found${found.folder ? ` in ${found.folder}` : ""}. These settings fit most ${found.framework} sites.` : "No known framework was found. Say what to run, if anything.";
    };
    drawAbout(plan);
    const aboutServer = el("div", { className: "site-server-notes" });
    const drawServer = () => {
      const on = Boolean(v.servers && start.value.trim());
      const at = `https://${name.value.trim() || "name"}--${p.owner}.${v.domain}`;
      aboutServer.replaceChildren(...(on ? [
        note("The server listens on the port in PORT. It starts for the first visitor and stops 10 minutes after the last one."),
        note("It has no internet, and what it writes is gone when it stops."),
        ...(framework === "Astro" ? [note(`For Astro's own forms, add ${at} to security.allowedDomains in its config.`)] : [])] : []));
    };
    start.addEventListener("input", drawServer);
    name.addEventListener("input", drawServer);
    drawServer();
    // another folder that was found comes with its own settings
    const inFolder = () => folder.value.trim().replace(/^\/+|\/+$/g, "");
    folder.addEventListener("input", () => {
      const found = v.plans?.find((f) => f.folder === inFolder());
      if (!found) return;
      for (const [f, value] of [[install, found.install], [build, found.build], [output, found.output], [start, found.start]]) f.value = value ?? "";
      drawAbout(found);
      drawServer();
    });
    const said = el("div", { hidden: true });
    const go = el("c-button", { type: "submit", size: "tiny", label: "Make the site" });
    const form = el("form", { className: "site-form", onsubmit: async (e) => {
      e.preventDefault();
      said.hidden = true;
      go.disabled = true;
      try {
        draw(await host.data.changeSite(p.repo, { to: "setUp", name: name.value.trim(), install: install.value.trim(), build: build.value.trim(), output: output.value.trim(), ...(inFolder() && { folder: inFolder() }), ...(v.servers && start.value.trim() && { start: start.value.trim() }) }));
        host.toast("Site made");
      } catch (err) { said.replaceChildren(el("c-notice", { failure: err })); said.hidden = false; go.disabled = false; }
    } }, name, address, folder, install, build, output, ...(v.servers ? [start, aboutServer] : []), el("div", { className: "buttons" }, go), said);
    return card("Make a site from this repository",
      about, form, note(`Pushes to ${v.branch} go live. site.yml is added to the repository and builds each push; you can change it.`),
      note("Builds run only on your own boxes, so that nobody else can change the files before they are published."),
      note("Anyone can read everything in the built folder, also when the repository is private. Hidden files such as .env are left out."));
  }

  function schedule(site) {
    const own = site.again === "own";
    const pick = el("c-select", { label: "Build again", bare: true, size: "small", disabled: own, options: [
      ...(own ? [{ value: "own", label: "As site.yml says" }] : []),
      { value: "never", label: "At pushes only" }, { value: "hour", label: "Every hour" }, { value: "day", label: "Every day" }, { value: "week", label: "Every week" }] });
    pick.value = site.again ?? "never";
    pick.addEventListener("change", async () => {
      pick.disabled = true;
      try { await change({ to: "again", every: pick.value }, "Saved"); } catch { pick.value = site.again ?? "never"; pick.disabled = false; }
    });
    return el("section", { className: "card set inline site-again" }, el("div", { className: "grow-row site-switch" }, el("h2", { text: "Build again without a push" }),
      note("For a site that fetches what it shows. A device of yours has to be on; one missed is made up for when it is. A build that changes nothing is not kept.")), pick);
  }

  function starts(site) {
    const command = el("c-field", { label: "Start command" });
    command.value = site.start;
    const save = el("c-button", { type: "submit", size: "small", label: "Save", disabled: true });
    const said = el("div", { hidden: true });
    command.addEventListener("input", () => { save.disabled = !command.value.trim() || command.value.trim() === site.start; });
    return el("section", { className: "card set site-start" }, el("h2", { text: "Server" }),
      note("It listens on the port in PORT, starts for the first visitor and stops 10 minutes after the last one. It has no internet, and what it writes is gone when it stops."),
      el("form", { className: "site-form", onsubmit: async (e) => {
        e.preventDefault();
        save.disabled = said.hidden = true;
        try { draw(await host.data.changeSite(p.repo, { to: "start", start: command.value.trim() })); host.toast("Used from the next build on"); }
        catch (err) { said.replaceChildren(el("c-notice", { failure: err })); said.hidden = save.disabled = false; }
      } }, command, el("div", { className: "buttons" }, save), said));
  }

  function theSite({ site, domain }) {
    const pushes = site.deployments.filter((d) => !d.pull);
    const previews = site.deployments.filter((d) => d.pull);
    const live = pushes.find((d) => d.live);
    const about = (d) => el("span", { className: "by" }, show.commit(d.commit), el("span", { text: show.ago(d.built) }), el("span", { text: `${d.files} ${d.files === 1 ? "file" : "files"}, ${size(d.bytes)}` }));
    const newest = pushes[0];
    const putLive = (d) => {
      const back = d !== newest;
      confirmPopup({ title: back ? "Go back to this?" : "Put this live?", danger: false, yes: back ? "Go back" : "Put live",
        text: back ? "New pushes are built, but wait until you put one live." : "New pushes go live again.",
        onyes: () => change({ to: "live", id: d.id, hold: back }, back ? "Went back" : "Live") });
    };
    const under = ([press, body]) => [el("div", { className: "outs" }, press), body];
    const log = (run) => (run ? under(logOf(p, host, run)) : []);
    const row = (d, ...end) => el("div", { className: "rrow site-row" }, el("div", { className: "what" },
      el("span", { className: "head" }, el("b", { text: d.summary || "A commit" }), d.live ? el("c-badge", { text: "Live", tone: "green" }) : null), about(d), ...log(d.run)), el("span", { className: "end" }, ...end));
    const open = (d) => asks("Open", () => host.data.openDeployment(p.repo, d.id), host);
    const drop = (d) => el("c-iconbutton", { icon: "trash", label: `Delete the deployment ${d.summary}`, onclick: () => confirmPopup({
      title: "Delete this deployment?", text: "Its files leave your boxes. You cannot go back to it.", yes: "Delete", onyes: () => change({ to: "forget", id: d.id }, "Deleted") }) });
    const toggle = (title, text, on, what) => {
      const t = el("c-toggle", { label: title });
      t.checked = on;
      t.addEventListener("change", async (e) => { try { await change(what(e.detail), "Saved"); } catch { t.checked = on; } });
      return el("section", { className: "card set inline" }, el("div", { className: "grow-row site-switch" }, el("h2", { text: title }), note(text)), t);
    };
    const bad = site.failed;
    const now = site.building;
    // what comes of it is drawn: queued, building, or why it could not start
    const again = () => asks("Build again", async () => draw(await host.data.changeSite(p.repo, { to: "build" })), host);
    const address = `${site.label}.${domain}`;
    const stands = live ? `Shows “${live.summary || "a commit"}”, pushed to ${site.branch}.`
      : now ? "The first deployment is being built. It goes live when the build has passed."
        : site.unbuilt ? "Nothing is live yet. The first deployment goes live once it is built."
          : `Nothing is live yet. The next push to ${site.branch} goes live once it is built.`;
    return [
      site.suspended ? el("c-notice", { tone: "warn", text: "Commonty's admins suspended this site after a report. Visitors get a page that says so. Your repository and deployments are not touched. Write to abuse@commonty.org if you think this is a mistake." }) : null,
      site.wrong ? el("c-notice", { tone: "warn", text: `A check ${show.ago(site.wrong.at)} got something at ${site.wrong.path} that you did not deploy. A box, or the way to it, changed it. Visitors may get it too: take the site down if you are not sure.` }) : null,
      site.out ? el("c-notice", { tone: "warn", text: `${site.out === 1 ? "A box was" : `${site.out} boxes were`} taken out of this site: ${site.out === 1 ? "it" : "they"} sent visitors something you did not deploy. The other boxes go on serving it.` },
        button("Let back in", () => confirmPopup({ title: "Let it hold the site again?", danger: false, yes: "Let back in",
          text: "Do this only if you know why the answer was wrong. If it happens again, it is taken out again.", onyes: () => change({ to: "letBack" }, "Let back in") }))) : null,
      site.held ? el("c-notice", { text: "You went back to an earlier deployment. New pushes wait until you put one live." }) : null,
      bad ? el("section", { className: "card set site-failed" }, el("h2", { text: bad.passed ? "The last build was not deployed" : "The last build failed" }),
        note(`“${bad.summary || "A commit"}”, ${show.ago(bad.at)}. ${bad.passed ? "The end of its log says why." : ""}${live ? " What is live stays." : ""}`.replace(/ +/g, " ").trim()), ...log(bad.run), now ? null : el("div", { className: "buttons" }, again())) : null,
      site.unbuilt && !now ? el("section", { className: "card set site-unbuilt" }, el("h2", { text: "The build has not started yet" }),
        note(`“${site.unbuilt.summary || "A commit"}” waits. It is started by itself as soon as it can be.`), el("p", { className: "note mono", text: site.unbuilt.why })) : null,
      el("section", { className: "card set inline site-address" }, el("div", { className: "grow-row site-switch" },
        el("span", { className: "with-copy" }, el("h2", { text: address }), show.copy(`https://${address}`, "Copy the address")), note(stands)),
      live && !site.mineOnly ? asks("Visit", () => host.data.visitSite(p.repo), host, "primary") : null),
      live && !site.mineOnly ? visits : null,
      el("div", { className: "tools" }, el("h1", { text: "Deployments" }), el("span", { className: "grow" }), el("span", { className: "note", text: "The last 10 are kept" }), pushes.length > 0 && !bad && !now && !site.unbuilt ? again() : null),
      el("div", { className: "card rrows" }, now ? el("div", { className: "rrow site-building" }, el("div", { className: "what" },
        el("span", { className: "head" }, el("b", { text: now.summary || "A commit" }), el("c-badge", { text: now.waits ? "Queued" : "Building", tone: "blue" })),
        el("span", { className: "by" }, show.commit(now.commit), now.waits ? el("span", { text: "Starts when a box of yours is free" }) : null),
        ...(now.waits ? [] : under(followLog(p, host, now)))),
      el("span", { className: "end" }, link(show.actions, { className: "gbtn", text: "See the run" }))) : null, ...(pushes.length ? pushes.map((d) => row(d, open(d), ...(d.live ? [] : [button(d === newest ? "Put live" : "Go back to this", () => putLive(d)), drop(d)])))
        : now ? [] : [nothing("No deployments yet")])),
      previews.length ? el("div", { className: "tools" }, el("h1", { text: "Previews" })) : null,
      previews.length ? el("div", { className: "card rrows" }, ...previews.map((d) => row(d, open(d), link(show.pull(d.pull), { className: "gbtn", text: `Pull request ${d.pull}` })))) : null,
      domains(site),
      site.start ? starts(site) : null,
      schedule(site),
      toggle("Anyone can open previews", "Each pull request of yours gets an address of its own until it is closed. Off, only you can open them, here in the app.", site.openPreviews, (open) => ({ to: "previews", open })),
      toggle("My hardware only", "Only your own boxes hold the site. When they are offline, so is the site.", site.mineOnly, (on) => ({ to: "mineOnly", on })),
      el("section", { className: "card set danger-zone" }, el("div", { className: "grow-row" }, el("h2", { text: "Take this site down" }),
        button("Take down", () => confirmPopup({ title: "Take this site down?", text: "Its deployments are deleted. The repository stays, and so does site.yml in it.", yes: "Take down",
          onyes: () => change({ to: "remove" }, "The site is down") }), "danger"))),
    ].filter(Boolean);
  }

  host.data.site(p.repo).then(draw).catch((e) => main.replaceChildren(el("c-empty", { failure: e })));
}
