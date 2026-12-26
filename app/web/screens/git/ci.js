// The CI parts of a repository's pages (docs/design/ci.md): a run still going,
// a run's summary, and, in the member's own settings, the secrets jobs may be
// given and what a failed job does to the others. A summary is whatever a
// job wrote: drawn by kit/markdown.js, which never reads markup, without links
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/field.js";
import { markdown } from "../../kit/markdown.js";
import { says } from "../../kit/failure.js";

export function ciData(call, wrote) {
  return {
    workflows: (r, ref) => call({ do: "workflows", repo: r, ref: ref ?? null }),
    runWorkflow: (r, workflow, ref, inputs) => wrote(call({ do: "runWorkflow", repo: r, workflow, ref: ref ?? null, inputs })),
    runSummary: (r, run) => call({ do: "runSummary", repo: r, run }),
    runLog: (r, run) => call({ do: "runLog", repo: r, run }),
    runLive: (r, commit, workflow, job) => call({ do: "runLive", repo: r, commit, workflow, job: job ?? null }),
    runPage: (r, commit, workflow) => call({ do: "runPage", repo: r, commit, workflow }),
    runSteps: (r, run) => call({ do: "runSteps", repo: r, run }),
    runStop: (r, commit, workflow) => wrote(call({ do: "runStop", repo: r, commit, workflow })),
    runAgain: (r, commit, workflow, all) => wrote(call({ do: "runAgain", repo: r, commit, workflow, all })),
    secrets: (r) => call({ do: "secrets", repo: r }),
    setSecret: (r, name, value, branches, workflows) => wrote(call({ do: "secretSet", repo: r, name, value, branches, workflows })),
    deleteSecret: (r, name, environment) => wrote(call({ do: "secretDelete", repo: r, name, environment: environment ?? null })),
    environments: (r) => call({ do: "environments", repo: r }),
    setEnvironment: (r, name, branches, approve) => wrote(call({ do: "environmentSet", repo: r, name, branches, approve })),
    deleteEnvironment: (r, name) => wrote(call({ do: "environmentDelete", repo: r, name })),
    setEnvironmentSecret: (r, environment, name, value) => wrote(call({ do: "secretSet", repo: r, name, value, environment })),
    environmentWaiting: (r) => call({ do: "environmentWaiting", repo: r }),
    approveRun: (r, run, environment) => wrote(call({ do: "environmentApprove", repo: r, run, environment })),
    onFailure: (r, choice) => call({ do: "onFailure", repo: r, choice: choice ?? null }),
  };
}

// a run not yet over, or a workflow file that could not start and why: it
// has no record to read or delete
export function liveRun(run, commitLink) {
  if (run.conclusion === "invalid") {
    return el("div", { className: "rrow" },
      el("div", { className: "what" },
        el("span", { className: "head" }, el("c-badge", { text: "Could not start", tone: "red" }), el("span", { className: "wf mono", text: run.workflow, title: run.workflow })),
        el("span", { className: "by" }, commitLink, el("span", { className: "why", text: run.why }))));
  }
  const failed = run.conclusion !== "running";
  return el("div", { className: "rrow" },
    el("div", { className: "what" },
      el("span", { className: "head" }, el("c-badge", { text: failed ? "Failed" : "Running", tone: failed ? "red" : "blue" }),
        run.job ? el("b", { text: run.job }) : null, el("span", { className: "wf mono", text: run.workflow, title: run.workflow })),
      el("span", { className: "by" }, commitLink, failed && run.conclusion !== "failed" ? el("span", { text: run.conclusion.replace(/^failed, /, "") }) : null)));
}

// a button that shows the summary under the run, and hides it again
export function summaryOf(p, host, run) {
  if (!(run.outputs ?? []).some((o) => o.name === "summary.md")) return [];
  const [button, body] = shown("Summary", "md run-summary", host, async () => markdown((await host.data.runSummary(p.repo, run.run)).text, { link: () => null }));
  return [el("div", { className: "outs" }, button), body];
}

// a run's log as it reads without a terminal: colours dropped
const COLOURS = /\x1b\[[0-9;?]*[A-Za-z]/g;

export const logOf = (p, host, run, label = "Build log") => shown(label, "run-log", host, async () => {
  const { text, cut } = await host.data.runLog(p.repo, run);
  const lines = text.replace(COLOURS, "").trimEnd();
  return el("pre", { tabIndex: 0, ariaLabel: label, text: `${cut ? "The start is left out: the whole log is under Actions.\n\n" : ""}${lines || "The build said nothing."}` });
});

// Asks every three seconds for the log so far of a job still going on, while
// `wanted()`. `drawn(text)` shows it, `say(why)` says in words what is not
// there; what is shown stays when a box does not answer. Shared by a site's
// build and a run's page
export function follow(p, host, { commit, workflow, job }, { wanted, drawn, say }) {
  let timer = 0, had = false;
  const look = async () => {
    clearTimeout(timer);
    if (!wanted()) return;
    let again = true;
    try {
      const { here, text, cut } = await host.data.runLive(p.repo, commit, workflow, job);
      if (!wanted()) return;
      again = here;
      if (text !== null) { had = true; drawn(text.replace(COLOURS, "").trimEnd()); }
      say(!here ? "Another of your devices follows this build. The log is here once it ends." : text === null ? "Nothing yet." : cut ? "The start is left out until the build ends." : "");
    } catch { if (!had) say("Your box did not answer yet."); }
    if (again) timer = setTimeout(look, 3000);
  };
  return { look, stop: () => clearTimeout(timer) };
}

// what grows in `box` is followed at its end, and left where it is when
// someone reads further up
export function atEnd(box, change) {
  const end = box.scrollHeight - box.scrollTop - box.clientHeight < 24;
  change();
  if (end) box.scrollTop = box.scrollHeight;
}

// the log of a site's build, followed while it is shown. The page is drawn
// anew when the build moves on: a log that was open is open again
let followed = "";
export function followLog(p, host, { commit, workflow }) {
  const its = `${p.owner}/${p.repo} ${commit}`;
  const label = "Build log";
  const says = el("p", { className: "note" });
  const pre = el("pre", { tabIndex: 0, ariaLabel: label, hidden: true });
  const body = el("div", { className: "run-log", hidden: true }, says, pre);
  const button = opener(label, () => show(body.hidden));
  const say = (text) => { says.textContent = text; says.hidden = !text; };
  const live = follow(p, host, { commit, workflow }, { say, wanted: () => !body.hidden && body.isConnected,
    drawn: (text) => { pre.hidden = false; atEnd(pre, () => { pre.textContent = text; }); } });
  const show = (on) => {
    live.stop();
    body.hidden = !on;
    button.ariaExpanded = String(on);
    followed = on ? its : "";
    if (on) { if (pre.hidden) say("Nothing yet."); live.look(); }
  };
  if (followed === its) queueMicrotask(() => show(true));
  return [button, body];
}

const opener = (label, onclick) => el("button", { type: "button", className: "out", text: label, ariaExpanded: "false", onclick });

// a button, and what it shows under itself once asked for, and hides again
function shown(label, className, host, load) {
  const body = el("div", { className, hidden: true });
  const button = opener(label, async () => {
    if (body.childNodes.length) body.hidden = !body.hidden;
    else {
      button.disabled = true;
      try { body.append(await load()); body.hidden = false; }
      catch (e) { host.fail(e); }
      finally { button.disabled = false; }
    }
    button.ariaExpanded = String(!body.hidden);
  });
  return [button, body];
}

const list = (text) => text.split(",").map((s) => s.trim()).filter(Boolean);
const field = (label, input) => el("label", {}, el("span", { className: "label", text: label }), input);
const text = (props) => el("input", { autocomplete: "off", spellcheck: false, ...props });

// starts a workflow by hand: a branch or tag, then one of the workflows there
// with its inputs
export function runCard(p, host, started) {
  const ref = text({ ariaLabel: "Branch or tag", placeholder: "default branch", className: "mono" });
  const pick = el("c-select", { label: "Workflow" });
  const inputs = el("div", {});
  const said = el("span", { className: "said", role: "alert" });
  const go = el("c-button", { type: "submit", label: "Run" });
  go.disabled = true;
  let all = [], read = () => ({});
  const draw = () => {
    const fields = (all.find((w) => w.workflow === pick.value)?.inputs ?? []).map((i) => {
      const choices = i.type === "boolean" ? ["false", "true"] : i.type === "choice" ? i.options : null;
      const label = i.required ? `${i.name} (required)` : i.name;
      const control = choices ? el("c-select", { label, options: choices.map((c) => ({ value: c })) }) : text({ ariaLabel: i.name });
      control.value = i.default ?? choices?.[0] ?? "";
      return { name: i.name, control, row: choices ? control : field(label, control) };
    });
    inputs.replaceChildren(...fields.map((f) => f.row));
    // an empty field is left out, so the workflow's own default stands
    read = () => Object.fromEntries(fields.filter((f) => f.control.value !== "").map((f) => [f.name, f.control.value]));
  };
  const load = async () => {
    go.disabled = true;
    said.textContent = "";
    try {
      all = await host.data.workflows(p.repo, ref.value.trim() || null);
      pick.options = all.map((w) => ({ value: w.workflow, label: w.name || w.workflow }));
      pick.value = all[0]?.workflow;
      go.disabled = !all.length;
      if (!all.length) said.textContent = "No workflow there can be run by hand";
    } catch (e) { all = []; pick.options = []; said.textContent = String(e); }
    draw();
  };
  pick.addEventListener("change", draw);
  ref.addEventListener("change", load);
  const form = el("form", { onsubmit: async (e) => {
    e.preventDefault();
    said.textContent = "";
    go.disabled = true;
    try {
      const r = await host.data.runWorkflow(p.repo, pick.value, ref.value.trim() || null, read());
      host.toast(r.queued === 1 ? "Queued 1 job" : `Queued ${r.queued} jobs`);
      started();
    } catch (err) { said.textContent = String(err); }
    finally { go.disabled = false; }
  } }, field("Branch or tag", ref), pick, inputs, el("div", { className: "buttons" }, go), said);
  load();
  return el("section", { className: "card set ci-run" }, el("h2", { text: "Run a workflow" }), form);
}

function secretsCard(p, host) {
  const rows = el("div", { className: "rrows" }, el("span", { className: "note", text: "Loading" }));
  const name = text({ ariaLabel: "Secret name", placeholder: "DEPLOY_TOKEN", className: "mono" });
  const value = el("textarea", { ariaLabel: "Secret value", rows: 2, autocomplete: "off", spellcheck: false, className: "mono secret" });
  const branches = text({ ariaLabel: "Branches", placeholder: "any branch" });
  const workflows = text({ ariaLabel: "Workflows", placeholder: "any workflow" });
  const said = el("span", { className: "said", role: "alert" });
  const save = el("button", { type: "submit", className: "gbtn primary", text: "Save secret" });
  let all = [];
  const draw = () => rows.replaceChildren(...(all.length ? all.map((s) => {
    const remove = el("button", { type: "button", className: "gbtn", text: "Delete", onclick: async () => {
      if (remove.textContent === "Delete") { remove.textContent = `Delete ${s.name}?`; remove.classList.add("danger"); return; }
      remove.disabled = true;
      try { await host.data.deleteSecret(p.repo, s.name); all = all.filter((x) => x !== s); host.toast("Secret deleted"); draw(); }
      catch (e) { host.fail(e); remove.disabled = false; }
    } });
    const only = [s.branches?.length ? `branches ${s.branches.join(", ")}` : "", s.workflows?.length ? `workflows ${s.workflows.join(", ")}` : ""].filter(Boolean).join("; ");
    return el("div", { className: "rrow" }, el("div", { className: "what" }, el("span", { className: "head" }, el("b", { className: "mono", text: s.name })),
      el("span", { className: "by" }, el("span", { text: only || "any branch and workflow" }))), remove);
  }) : [el("span", { className: "note", text: "No secrets" })]));
  const form = el("form", { onsubmit: async (e) => {
    e.preventDefault();
    said.textContent = "";
    save.disabled = true;
    try {
      const made = { name: name.value.trim(), branches: list(branches.value), workflows: list(workflows.value) };
      await host.data.setSecret(p.repo, made.name, value.value, made.branches, made.workflows);
      value.value = ""; name.value = ""; branches.value = ""; workflows.value = "";
      all = [...all.filter((x) => x.name !== made.name), made].sort((a, b) => a.name.localeCompare(b.name));
      host.toast(`Saved ${made.name}`);
      draw();
    } catch (err) { says(said, err); }
    finally { save.disabled = false; }
  } }, field("Name", name), field("Value", value), field("Only on these branches", branches), field("Only for these workflows", workflows),
    el("div", { className: "buttons" }, save), said);
  host.data.secrets(p.repo).then((s) => { all = s; draw(); }).catch((e) => rows.replaceChildren(says(el("span", { className: "note" }), e)));
  return el("section", { className: "card set ci-secrets" }, el("h2", { text: "CI secrets" }),
    el("p", { className: "note", text: "Given to jobs on your own boxes, never to a pull request from someone else. A value cannot be read back." }), rows, form);
}

function onFailureCard(p, host) {
  const select = el("c-select", { label: "When a job fails", bare: true, disabled: true, options: [
    { value: "default", label: "Finish the others; stop them in the merge queue" }, { value: "finish", label: "Finish the others" }, { value: "stop", label: "Stop the others" }] });
  let kept = "default";
  select.addEventListener("change", async () => {
    select.disabled = true;
    try { await host.data.onFailure(p.repo, select.value); kept = select.value; host.toast("Saved"); }
    catch (e) { select.value = kept; host.fail(e); }
    finally { select.disabled = false; }
  });
  host.data.onFailure(p.repo).then((r) => { kept = r.onFailure ?? "default"; select.value = kept; select.disabled = false; }).catch((e) => host.fail(e));
  return el("section", { className: "card set inline" }, el("div", { className: "grow-row ci-fails" }, el("h2", { text: "When a job fails" }),
    el("p", { className: "note", text: "A workflow that says otherwise is followed." })), select);
}

// a button that asks once more before it deletes
function twice(host, what, done) {
  let asked = false;
  const b = el("c-button", { variant: "secondary", label: "Delete", onclick: async () => {
    if (!asked) { asked = true; b.update({ label: `Delete ${what}?`, variant: "danger" }); return; }
    b.disabled = true;
    try { await done(); }
    catch (e) { host.fail(e); b.disabled = false; }
  } });
  return b;
}

// the environments jobs name, each with who may deploy to it and its secrets
function environmentsCard(p, host) {
  const rows = el("div", { className: "rrows" }, el("span", { className: "note", text: "Loading" }));
  let all = [];
  const load = () => host.data.environments(p.repo).then((e) => { all = e; draw(); })
    .catch((e) => rows.replaceChildren(el("span", { className: "note", text: String(e) })));
  const draw = () => rows.replaceChildren(...(all.length ? all.flatMap((env) => {
    const who = env.branches.length ? env.branches.join(", ") : "the default branch";
    const name = el("c-field", { label: `Secret name for ${env.name}`, placeholder: "DEPLOY_TOKEN", className: "mono" });
    const value = el("c-field", { label: `Secret value for ${env.name}`, lines: 2, className: "mono secret" });
    const add = el("form", { onsubmit: async (e) => {
      e.preventDefault();
      try { await host.data.setEnvironmentSecret(p.repo, env.name, name.value.trim(), value.value); host.toast(`Saved ${name.value.trim()}`); load(); }
      catch (err) { host.fail(err); }
    } }, name, value, el("div", { className: "buttons" }, el("c-button", { type: "submit", variant: "secondary", label: "Save secret" })));
    return [el("div", { className: "rrow" }, el("div", { className: "what" }, el("span", { className: "head" }, el("b", { className: "mono", text: env.name })),
      el("span", { className: "by" }, el("span", { text: `${who}${env.approve ? "; each run waits for your approval" : ""}` }))),
      twice(host, env.name, async () => { await host.data.deleteEnvironment(p.repo, env.name); host.toast("Environment deleted"); await load(); })),
    ...env.secrets.map((s) => el("div", { className: "rrow ci-of" }, el("div", { className: "what" }, el("span", { className: "head" }, el("span", { className: "mono", text: s }))),
      twice(host, s, async () => { await host.data.deleteSecret(p.repo, s, env.name); host.toast("Secret deleted"); await load(); }))),
    el("details", {}, el("summary", { text: `Add a secret to ${env.name}` }), add)];
  }) : [el("span", { className: "note", text: "No environments" })]));
  const name = el("c-field", { label: "Environment name", placeholder: "production", className: "mono" });
  const branches = el("c-field", { label: "Branches that may deploy", placeholder: "the default branch" });
  const approve = el("c-check", { label: "Each run waits for your approval", checked: false });
  const said = el("span", { className: "said", role: "alert" });
  const form = el("form", { onsubmit: async (e) => {
    e.preventDefault();
    said.textContent = "";
    try {
      await host.data.setEnvironment(p.repo, name.value.trim(), list(branches.value), approve.checked);
      host.toast(`Saved ${name.value.trim()}`);
      name.value = ""; branches.value = ""; approve.checked = false;
      load();
    } catch (err) { said.textContent = String(err); }
  } }, name, branches, approve,
    el("p", { className: "note", text: "Without approval, anyone who may push to an allowed branch can use its secrets." }),
    el("div", { className: "buttons" }, el("c-button", { type: "submit", label: "Save environment" })), said);
  load();
  return el("section", { className: "card set ci-secrets" }, el("h2", { text: "Environments" }),
    el("p", { className: "note", text: "A job that names one runs only from a branch it allows, on your own boxes, and never for a pull request." }), rows, el("h3", { text: "New environment" }), form);
}

// the runs held for the owner's approval; nothing is shown when there is none
export function approvals(p, host) {
  const box = el("div", { className: "card rrows", hidden: true });
  const load = () => host.data.environmentWaiting(p.repo).then((waiting) => {
    // one button a run and environment, however many jobs wait
    const held = new Map();
    for (const w of waiting) {
      const at = `${w.run} ${w.environment}`;
      held.set(at, { ...w, jobs: [...(held.get(at)?.jobs ?? []), w.job] });
    }
    box.hidden = !held.size;
    box.replaceChildren(...[...held.values()].map((w) => {
      const approve = el("c-button", { label: `Approve for ${w.environment}`, onclick: async () => {
        approve.disabled = true;
        try { await host.data.approveRun(p.repo, w.run, w.environment); host.toast("Approved"); await load(); }
        catch (e) { host.fail(e); approve.disabled = false; }
      } });
      return el("div", { className: "rrow" }, el("div", { className: "what" },
        el("span", { className: "head" }, el("c-badge", { text: "Waiting", tone: "blue" }), el("b", { text: w.jobs.join(", ") })),
        el("span", { className: "by" }, el("span", { className: "mono", text: `${w.branch} ${w.commit.slice(0, 7)}` }))), approve);
    }));
  }).catch((e) => host.fail(e));
  load();
  return box;
}

export const ciSettings = (p, host) => [secretsCard(p, host), environmentsCard(p, host), onFailureCard(p, host)];
