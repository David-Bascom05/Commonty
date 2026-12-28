//! The walk's steps of git, and what its made-up account answers them.
//! Seconds: 103
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(700, desktop)],
    phone: &[(400, phone)],
    helpers: &[HELPERS],
    answers,
    on_device,
    set,
};

// the page helpers only these steps use
const HELPERS: &str = "Object.assign(window.__w, {\
  openRepo(name) { window.__repo = -1; const t = performance.now(); const shown = () => document.querySelector('c-repohead .repo')?.textContent === name && [...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md';\
    const o = new MutationObserver(() => { if (shown()) { window.__repo = performance.now() - t; o.disconnect(); } }); o.observe(document.body, { childList: true, subtree: true }); this.click('.git-home .repo-row .rname', name); },\
  async largeTabs(name) { const got = {}, wait = (ms) => new Promise((r) => setTimeout(r, ms));\
    for (const tab of ['Issues', 'Pull requests', 'Commits', 'Branches', 'Tags', 'Releases', 'Packages', 'Actions', 'Activity', 'Images', 'Settings', 'Code']) {\
      const t = performance.now(); this.click('c-repohead .tabs a', tab); got[tab] = -1;\
      while (performance.now() - t < 2500) { await wait(20); const main = document.querySelector('.git-page'); if (document.querySelector('c-repohead .tabs a[aria-selected=true]')?.textContent.startsWith(tab) && main?.textContent.trim() && !main.textContent.includes('Loading…')) { got[tab] = Math.round(performance.now() - t); break; } } }\
    got.whole = (await this.world({ gitWhole: name })).whole; window.__tabs = got; },\
  openLarge(name) { const t = performance.now(), l = window.__large = {}, at = { files: () => document.querySelectorAll('.tree-card .frow .fname').length === 9, commit: () => document.querySelector('.tree-card .last-bar .cmsg')?.textContent === 'Build 4999', readme: () => document.querySelector('.readme .md h1')?.textContent === 'Workshop' };\
    const o = new MutationObserver(() => { for (const [k, there] of Object.entries(at)) if (!(k in l) && there()) l[k] = Math.round(performance.now() - t); if (Object.keys(l).length === 3) { o.disconnect(); this.world({ gitWhole: name }).then((w) => { l.whole = w.whole; }); } });\
    o.observe(document.body, { childList: true, subtree: true, characterData: true }); this.click('.git-home .repo-row .rname', name); },\
});";

fn desktop() -> Vec<Step> {
    vec![
        s("GitHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", "=document.querySelector('.git-home .main-col .empty') && document.querySelectorAll('.git-home .member-row').length === 3 && document.querySelector('c-header .search input').placeholder === 'Search code and repositories'"),
        s("GitNew", "__w.click('.git-home .head a.gbtn', 'New')", "#repo-name"),
        s("GitNewBadName", "__w.type('#repo-name', 'Gar den'); __w.click('.new-form button[type=submit]')", "=document.querySelector('.new-form .said').textContent === \"Letters, digits, '.', '_' and '-', starting with a letter or digit\""),
        // made on a slow network: the repository shows within 300 ms, saving, and is saved behind it
        still("GitSlowNetwork", "__w.world({ gitSlow: 800 })", "#repo-name", "only the walk's network changes: the page stays as it is"),
        s("GitCreated", "(() => { window.__made = -1; const t = performance.now(); __w.type('#repo-name', 'garden'); __w.type('#repo-about', 'Where and when to plant.'); __w.click('.new-form button[type=submit]'); setTimeout(() => { window.__made = document.querySelector('.empty-repo .push') && document.querySelector('.saving') ? performance.now() - t : -1; }, 0) })()", "=window.__made >= 0 && window.__made < 300 && !document.querySelector('.saving') && document.querySelector('.empty-repo .push')?.textContent.includes('commonty://david/garden') && document.querySelector('c-repohead c-badge').textContent === 'Private'"),
        s("GitPushed", "__w.world({ gitSlow: 0, gitPush: 'garden' }).then(() => __w.click('c-repohead .tabs a', 'Code'))", "=[...document.querySelectorAll('.frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md' && document.querySelector('.readme .md h1')?.textContent === 'Garden planner' && !document.querySelector('.readme script') && document.title !== 'pwned' && document.querySelector('.last-bar .cmsg').textContent === 'Beans, and watering'"),
        s("GitLastCommits", "", "=[...document.querySelectorAll('.frow a.cmsg')].map((m) => m.textContent).join() === 'First planting,Beans, and watering,First planting'"),
        s("GitClone", "__w.click('.tools .gbtn.primary', 'Clone')", "=!document.querySelector('.clone-pop').hidden && document.querySelector('.clone-pop').textContent.includes('commonty://david/garden') && !document.querySelector('.clone-pop').textContent.includes('https://')"),
        s("GitDownload", "__w.click('.clone-pop c-button button', 'Download zip')", "=[...document.querySelectorAll('.c-toast')].some((t) => /Saved to .*garden-main.*[.]zip/.test(t.textContent))"),
        s("GitBranchPicker", "__w.click('.tools .pop-wrap > .gbtn')", "=!document.querySelector('.branches-pop').hidden && document.querySelector('.branches-pop .item[aria-checked=true]')?.textContent === 'main'"),
        s("GitFolder", "__w.click('.frow .fname', 'src')", "=document.querySelector('.crumbs .here')?.textContent === 'src' && [...document.querySelectorAll('.frow .fname')].some((f) => f.textContent === 'main.rs')"),
        s("GitFile", "__w.click('.frow .fname', 'main.rs')", "=document.querySelectorAll('c-code .line').length === 5 && document.querySelector('c-code .lines').textContent.includes('println!(\"water\");') && document.querySelector('c-tree .leaf.on')?.textContent === 'main.rs'"),
        s("GitGoToFile", "__w.type('c-tree .find input', 'notes')", "=[...document.querySelectorAll('c-tree .leaf')].some((t) => t.textContent === 'docs/notes.md')"),
        s("GitCommits", "__w.click('c-repohead .tabs a', 'Commits')", "=document.querySelectorAll('.crow').length === 2 && document.querySelector('.crow .cmsg').textContent === 'Beans, and watering'"),
        s("GitCommit", "__w.click('.crow .cmsg', 'Beans, and watering')", "=[...document.querySelectorAll('c-diff .row.add .t')].some((t) => t.textContent === '    println!(\"water\");') && [...document.querySelectorAll('c-diff .row.del .t')].some((t) => t.textContent === '    println!(\"plant\");') && document.querySelector('.commit-card .body')?.textContent === 'The second season.'"),
        s("GitTags", "__w.click('c-repohead .tabs a', 'Tags')", "=document.querySelector('.git main h1')?.textContent === 'Tags' && !document.querySelector('.git main').textContent.includes('Loading…') && document.querySelector('c-repohead .tabs a[aria-selected=true]')?.textContent === 'Tags'"),
        s("GitBranches", "__w.click('c-repohead .tabs a', 'Branches')", "=document.querySelectorAll('.brow').length === 1 && document.querySelector('.brow c-badge')?.textContent === 'Default'"),
        s("GitNewBranch", "__w.click('.tools .gbtn', 'New branch'); __w.type('.new-branch input', 'winter'); __w.click('.new-branch button[type=submit]')", "=document.querySelectorAll('.brow').length === 2"),
        s("GitDeleteBranch", "__w.click('.brow .del')", ".brow .ask"),
        s("GitBranchDeleted", "__w.click('.brow .gbtn.danger', 'Delete')", "=document.querySelectorAll('.brow').length === 1"),
        // tabs on a slow network: each drawn within 50 ms from what was read before or read behind
        still("GitTabSlow", "__w.world({ gitSlow: 800 })", ".brow", "only the walk's network changes: the page stays as it is"),
        s("GitTabSettings", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Settings'); setTimeout(() => { window.__tab = document.querySelector('.setting input')?.value === 'garden' ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabCode", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Code'); setTimeout(() => { window.__tab = document.querySelectorAll('.frow .fname').length === 3 ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabCommits", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Commits'); setTimeout(() => { window.__tab = document.querySelectorAll('.crow').length === 2 ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabReleases", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Releases'); setTimeout(() => { window.__tab = (document.querySelector('.rels .rel') || document.querySelector('.rels .empty')?.textContent === 'No releases yet') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabActions", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Actions'); setTimeout(() => { window.__tab = (document.querySelector('.rrows .rrow') || document.querySelector('.rrows .empty')?.textContent === 'No runs yet') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabPackages", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Packages'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Packages' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabActivity", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Activity'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Activity' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        s("GitTabImages", "(() => { window.__tab = -1; const t = performance.now(); __w.click('c-repohead .tabs a', 'Images'); setTimeout(() => { window.__tab = document.querySelector('.repo-main h1')?.textContent === 'Images' && ![...document.querySelectorAll('.repo-main .empty')].some((e) => e.textContent === 'Loading…') ? performance.now() - t : -1; }, 0) })()", "=(window.__note = window.__tab < 0 ? 'it waits' : `drawn in ${Math.round(window.__tab)} ms`) && window.__tab >= 0 && window.__tab < 50"),
        still("GitTabFast", "__w.world({ gitSlow: 0 })", ".git", "only the walk's network changes: the page stays as it is"),
        s("GitIssues", "__w.click('c-repohead .tabs a', 'Issues')", "=document.querySelector('.trows .empty')?.textContent === 'No open issues' && document.querySelector('.states .state[aria-current=page]')?.textContent === '0 Open'"),
        s("GitNewIssue", "__w.click('.tools a.gbtn', 'New issue')", "#issue-title"),
        s("GitIssueOpened", "__w.type('#issue-title', 'Frost dates are wrong'); __w.type('#issue-body', '**Tomatoes** go out too early.'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead .num')?.textContent === ' #1' && document.querySelector('.tcomment.first .cbody strong')?.textContent === 'Tomatoes' && document.querySelector('.tstatus c-badge')?.textContent === 'Open'"),
        s("GitIssueComment", "__w.type('#comment-text', 'Moved to *May*.'); __w.click('.talk-box button[type=submit]')", "=document.querySelectorAll('.tcomment').length === 2 && document.querySelector('.tcomment:not(.first) .cbody em')?.textContent === 'May'"),
        s("GitIssueLabel", "__w.type('.add-label', 'bug'); document.querySelector('.label-form').requestSubmit()", "=[...document.querySelectorAll('.tlabels .glabel')].map((l) => l.textContent).join() === 'bug'"),
        s("GitIssueClosed", "__w.click('.talk-box .gbtn', 'Close as done')", "=document.querySelector('.tstatus c-badge')?.textContent === 'Closed' && [...document.querySelectorAll('.talk-box .gbtn')].some((b) => b.textContent === 'Reopen')"),
        s("GitIssuesOpenNone", "__w.click('c-repohead .tabs a', 'Issues')", "=document.querySelector('.trows .empty')?.textContent === 'No open issues' && [...document.querySelectorAll('.states .state')].map((s) => s.textContent).join() === '0 Open,1 Closed'"),
        s("GitIssuesClosed", "__w.click('.states .state', 'Closed')", "=[...document.querySelectorAll('.trow .ttitle')].map((t) => t.textContent).join() === 'Frost dates are wrong' && document.querySelector('.trow .glabel')?.textContent === 'bug'"),
        s("GitPulls", "__w.world({ gitBranch: 'garden' }).then(() => __w.click('c-repohead .tabs a', 'Pull requests'))", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests'"),
        s("GitNewPull", "__w.click('.tools a.gbtn', 'New pull request')", "=document.querySelector('#pull-head')?.value === 'beans' && document.querySelector('#pull-base')?.value === 'main' && document.querySelector('#pull-title')?.value === 'Beans'"),
        s("GitPullOpened", "__w.type('#pull-title', 'Where the beans go'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead .num')?.textContent === ' #2' && document.querySelector('.tstatus .branches')?.textContent === '· beans into main' && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge' && document.querySelector('.tside.checks .note')?.textContent === 'No checks on this revision' && [...document.querySelectorAll('.tevent')].some((e) => e.textContent.includes('opened revision 1'))"),
        s("GitPullFiles", "__w.click('.thread-main c-tabs a', 'Files')", "=document.querySelectorAll('.pull-file').length > 0 && document.querySelectorAll('.pull-file').length === document.querySelectorAll('.pull-file-row').length - 1 && document.querySelector('c-diff button.n')"),
        s("GitPullLine", "document.querySelector('c-diff button.n').click(); setTimeout(() => { __w.type('.line-form textarea', 'How far apart?'); __w.click('.line-form c-button button', 'Comment'); }, 300)", "=document.querySelector('c-diff .under .line-talk')?.textContent.includes('How far apart?') && !document.querySelector('.line-form')"),
        s("GitPullBack", "__w.click('.thread-main c-tabs a', 'Conversation')", "=document.querySelector('.tcomment a.where')?.textContent.endsWith('revision 1') && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge'"),
        s("GitPullMerged", "document.querySelector('.tside.merge select').value = 'squash'; __w.click('.tside.merge .gbtn', 'Merge')", "=document.querySelector('.tstatus c-badge')?.textContent === 'Merged' && document.querySelector('.tevent.merged')?.textContent.includes('merged') && !document.querySelector('.tside.merge')"),
        s("GitMergedBranch", "", "=[...document.querySelectorAll('.tside')].some((c) => !c.hidden && c.querySelector('h2')?.textContent === 'Branch' && c.textContent.includes('beans'))"),
        s("GitMergedBranchGone", "__w.click('.tside c-button button', 'Delete branch'); setTimeout(() => __w.click('.c-popup button', 'Delete branch'), 300)", "=![...document.querySelectorAll('.tside')].some((c) => !c.hidden && c.querySelector('h2')?.textContent === 'Branch') && !document.querySelector('.c-popup')"),
        s("GitPullsOpenNone", "__w.click('c-repohead .tabs a', 'Pull requests')", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests' && [...document.querySelectorAll('.states .state')].map((s) => s.textContent).join() === '0 Open,1 Closed'"),
        s("GitPullsMerged", "__w.click('.states .state', 'Closed')", "=[...document.querySelectorAll('.trow .ttitle')].map((t) => t.textContent).join() === 'Where the beans go' && document.querySelector('.trow .st-merged')"),
        s("GitMergedCommit", "__w.click('c-repohead .tabs a', 'Commits')", "=document.querySelector('.crow .cmsg')?.textContent === 'Where the beans go (#2)'"),
        s("GitActivity", "__w.click('c-repohead .tabs a', 'Activity')", "=Boolean(document.querySelector('c-year i.l1')) && /^[1-9][0-9]* commits? in the last year/.test(document.querySelector('.year-top b').textContent) && document.querySelector('.rows-of').textContent.includes('0 open · 1 closed') && document.querySelector('.year-card .note') !== null"),
        // the account's own year: this one repository's, and the way back to it
        s("GitAccountActivity", "window.__year = document.querySelector('.year-top b').textContent; __w.click('c-repohead .owner')", "=(window.__note = `${window.__year}: ${document.querySelector('.git-profile .year-card')?.textContent.slice(0, 200)}`) && document.querySelector('.git-profile .who h1')?.textContent === 'david' && document.querySelector('.git-profile .year-top b')?.textContent === window.__year && Boolean(document.querySelector('.git-profile c-year i.l1')) && !document.querySelector('.git-profile .year-card p.note') && [...document.querySelectorAll('.git-profile .year-card .about-line span:not(.note, .icon)')].map((r) => r.textContent).join() === 'garden'"),
        s("GitAccountRepo", "__w.click('.git-profile .year-card .about-line', 'garden')", "=document.querySelector('c-repohead .repo')?.textContent === 'garden' && document.querySelector('.year-top b')?.textContent === window.__year && !document.querySelector('.git-profile')"),
        s("GitSettings", "__w.click('c-repohead .tabs a', 'Settings')", "=document.querySelector('.settings-page input[aria-label=\\'Repository name\\']')?.value === 'garden'"),
        s("GitSettingsActions", "__w.click('.settings-side a', 'Actions')", "=document.querySelector('.ci-secrets .rrows')?.textContent === 'No secrets' && document.querySelector('select[aria-label=\\'When a job fails\\']:enabled')?.value === 'default'"),
        // an environment with a secret of its own, and a branch rule, each made and there after
        s("GitEnvironment", "(() => { const f = [...document.querySelectorAll('.ci-secrets')].find((c) => c.querySelector('h2').textContent === 'Environments').querySelector(':scope > form'); f.querySelector('c-field').value = 'production'; f.querySelector('c-check input').click(); f.querySelector('button[type=submit]').click(); })()", "=[...document.querySelectorAll('.ci-secrets .rrow')].some((r) => r.textContent.includes('production') && r.textContent.includes('the default branch; each run waits for your approval'))"),
        s("GitEnvironmentSecret", "(() => { const d = [...document.querySelectorAll('.ci-secrets details')].find((x) => x.textContent.includes('production')); d.open = true; const [name, value] = d.querySelectorAll('c-field'); name.value = 'DEPLOY_TOKEN'; value.value = 'made up'; d.querySelector('button[type=submit]').click(); })()", "=[...document.querySelectorAll('.ci-secrets .rrow.ci-of')].some((r) => r.textContent.includes('DEPLOY_TOKEN')) && !document.querySelector('.settings-page').textContent.includes('made up')"),
        s("GitRules", "__w.click('.settings-side a', 'Branch and tag rules')", "=document.querySelector('.rule-page .setting .note')?.textContent.startsWith('No rules')"),
        s("GitRule", "__w.click('.rule-bar button', 'New rule'); setTimeout(() => { document.querySelector('.rule-edit c-field').value = 'Main stays'; const add = [...document.querySelectorAll('.rule-edit c-select')].find((c) => c.textContent.includes('Add a rule')); add.value = 'nonFastForward'; add.dispatchEvent(new Event('change', { bubbles: true })); __w.click('.rule-edit button[type=submit]'); }, 300)", "=(window.__note = document.querySelector('.rule-edit .said')?.textContent || null, true) && document.querySelector('.rule-page .setting h3')?.textContent === 'Main stays' && document.querySelector('.rule-page .setting c-badge')?.textContent === 'Enforced'"),
        s("GitRuleKept", "__w.click('.rule-page .setting button', 'Edit')", "=document.querySelector('.rule-edit c-field')?.value === 'Main stays' && document.querySelector('.rule-list')?.textContent.includes('Refuse force pushes')"),
        s("GitMadePublic", "__w.click('.settings-side a', 'Access'); setTimeout(() => { __w.click('.settings-page button', 'Make public'); setTimeout(() => __w.click('.c-popup button', 'Make public'), 300); }, 300)", "=document.querySelector('c-repohead c-badge')?.textContent === 'Public' && [...document.querySelectorAll('.settings-page button')].some((b) => b.textContent === 'Make private')"),
        s("GitSearch", "__w.type('c-header .search input', 'plant'); document.querySelector('c-header .search input').dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter' }))", "=[...document.querySelectorAll('.git-search .repo-row .rname')].map((r) => r.textContent).join() === 'david/garden,ann/garden-planner'"),
        s("GitSearchCode", "__w.click('.git-search .kind', 'Code')", "=[...document.querySelectorAll('.hit-lines mark')].some((m) => m.textContent.toLowerCase() === 'plant') && [...document.querySelectorAll('.hit-head .path')].some((p) => p.textContent === 'src/main.rs')"),
        s("GitMemberRepo", "__w.click('.git-search .kind', 'Repositories'); setTimeout(() => __w.click('.repo-row .rname', 'ann/garden-planner'), 600)", "=document.querySelector('.readme .md h1')?.textContent === 'garden-planner' && ![...document.querySelectorAll('c-repohead .tabs a')].some((t) => t.textContent === 'Settings')"),
        s("GitMemberClone", "__w.click('.tools .gbtn.primary', 'Clone')", "=!document.querySelector('.clone-pop').hidden && document.querySelector('.clone-pop').textContent.includes('https://git.commonty.org/ann/garden-planner.git') && !document.querySelector('.clone-pop').textContent.includes('commonty://')"),
        s("GitMemberFork", "__w.click('.tools .gbtn', 'Fork')", "=!document.querySelector('.fork-pop').hidden && document.querySelector('.fork-pop .fork-name').value === 'garden-planner' && document.querySelector('.clone-pop').hidden"),
        // a file of someone's release: asked where, and said that it is there
        s("GitMemberFile", "__w.click('c-repohead .tabs a', 'Releases'); setTimeout(() => { __w.kept('recipes.pdf'); __w.click('.rel .asset .linkish', 'recipes.pdf'); }, 600)", "=window.__kept?.text === '%PDF- soups' && !document.querySelector('.rel .asset a') && document.querySelector('.rel .asset .linkish').disabled === false"),
        s("GitProfile", "__w.click('c-repohead .owner')", "=document.querySelector('.git-profile .who h1')?.textContent === 'ann' && document.querySelectorAll('.git-profile .repo-row').length === 2"),
        s("GitYours", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].map((r) => r.textContent).join() === 'garden'"),
        // Git's home after a restart (nothing kept in the page) with no
        // network, then a slow one: the list draws within 300 ms from the
        // device's own copy, the members' column and the fresh look after
        s("GitHomeNoNetwork", "__w.world({ offline: true, gitSlow: 5000 }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); })", ".home-page .apps"),
        s("GitHomeColdOffline", GIT_HOME_TIMED, "=window.__homeMs >= 0 && window.__homeMs < 300 && document.querySelector('.git-home .main-col .repo-row .rname')?.textContent === 'garden'"),
        s("GitHomeSlowNetwork", "__w.world({ offline: false, gitSlow: 800 }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); })", ".home-page .apps"),
        s("GitHomeColdSlow", GIT_HOME_TIMED, "=window.__homeMs >= 0 && window.__homeMs < 300 && document.querySelector('.git-home .main-col .repo-row .rname')?.textContent === 'garden'"),
        s("GitHomeMembersLate", "", "=document.querySelectorAll('.git-home .member-row').length > 0"),
        still("GitHomeFast", "__w.world({ gitSlow: 0 })", ".git-home .repo-row", "only the walk's network changes: the page stays as it is"),
        s("GitNotifications", "__w.click('.git-row .place.bell')", "=document.querySelector('.notif-page h1')?.textContent === 'Notifications' && document.querySelector('.nrows .empty')?.textContent === 'Nothing yet'"),
        s("GitAccountKeys", "__w.click('.git-row .place', 'Settings')", "=document.querySelector('.settings-side a[aria-current=page]')?.textContent === 'Keys' && document.querySelector('.settings-page.keys .key-form') !== null"),
        s("GitAccountKeyMade", "(() => { const f = document.querySelector('.key-form'); f.querySelector('c-field').value = 'Laptop editor'; [...f.querySelectorAll('.key-switch')].find((l) => l.textContent.startsWith('garden')).querySelector('c-toggle input, c-toggle button, c-toggle [role=switch]').click(); f.querySelector('button[type=submit]').click(); })()", "=document.querySelector('.made h2')?.textContent === 'Your new key' && document.querySelector('.made').textContent.includes('made-up-secret') && [...document.querySelectorAll('.keys-body c-row')].some((r) => r.textContent.includes('Laptop editor') && r.textContent.includes('garden'))"),
        s("GitAccountHeard", "__w.click('.settings-side a', 'Notifications')", "=[...document.querySelectorAll('.settings-page .setting')].some((r) => r.textContent.startsWith('garden') && r.querySelector('select:enabled')?.value === 'all')"),
        s("GitBackHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300)", ".git-home .repo-row"),
        s("GitOpenAgain", "__w.click('.repo-row .rname', 'garden')", "=document.querySelector('c-repohead .repo')?.textContent === 'garden'"),
        s("GitSettingsAgain", "__w.click('c-repohead .tabs a', 'Settings'); setTimeout(() => __w.click('.settings-side a', 'Danger zone'), 300)", ".danger-zone"),
        s("GitDelete", "__w.click('.danger-zone button', 'Delete'); __w.type('.confirm input', 'david/gardenx')", "=!document.querySelector('.confirm').hidden && [...document.querySelectorAll('.confirm button')].find((b) => b.textContent === 'Delete forever').disabled"),
        s("GitDeleted", "__w.type('.confirm input', 'david/garden'); __w.click('.confirm button', 'Delete forever')", "=document.querySelector('.git-home .main-col .empty')?.textContent === 'No repositories yet'"),
        // A repository opened cold, as after a restart (nothing of Git's kept
        // in the page or in memory) while Git's home takes its fresh look:
        // its real files within 100 ms, one opened before and ones never
        // opened (the fresh look of the list fetched them), on a fast
        // network and on one where every request to a box takes 800 ms
        s("GitColdRepos", "__w.world({ gitPush: 'orchard' }).then(() => __w.world({ gitPush: 'meadow' })).then(() => __w.world({ gitPush: 'hedge' })).then(() => { __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].map((r) => r.textContent).sort().join() === 'hedge,meadow,orchard'"),
        s("GitColdOpenedOnce", "__w.click('.repo-row .rname', 'orchard')", "=[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === 'docs,src,README.md'"),
        s("GitColdRestart", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdOpen", "__w.openRepo('orchard')", "=(window.__note = `opened before: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        s("GitColdRestartNew", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdNew", "__w.openRepo('meadow')", "=(window.__note = `never opened: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        s("GitColdRestartSlow", "__w.world({ gitSlow: 800, gitBoxSlow: 800 }).then(() => { window.__repo = -1; })", "=window.__repo === -1"),
        s("GitColdSlowHome", GIT_COLD, ".git-home .repo-row"),
        s("GitRepoColdSlow", "__w.openRepo('hedge')", "=(window.__note = `never opened, 800 ms network: files in ${Math.round(window.__repo)} ms${window.__repo < 0 ? ` (shown: ${document.querySelector('c-repohead .repo')?.textContent} ${[...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join()} ${window.__errors.slice(-3).join(' ')})` : ''}`) && window.__repo >= 0 && window.__repo < 100"),
        still("GitColdFast", "__w.world({ gitSlow: 0, gitBoxSlow: 0 })", "=document.querySelector('.readme .md h1')?.textContent === 'Garden planner'", "only the walk's network changes: the page stays as it is"),
        // a file drawn as what it is (docs/design/previews.md), its text, and
        // a change of it drawn before and after and as one
        s("GitPart", "__w.world({ gitPart: 'hedge' }).then(() => __w.click('c-repohead .tabs a', 'Code'))", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'part.stl')"),
        s("GitPartDrawn", "__w.click('.frow .fname', 'part.stl')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state} in ${Math.round(document.querySelector('c-preview')?.took)} ms: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 18 mm'"),
        s("GitPartText", "__w.click('c-preview [role=tab]', 'Text')", "=document.querySelector('c-preview c-code .lines')?.textContent.includes('solid post')"),
        // drawn, and not only said to be: its picture holds this colour
        s("GitBoard", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'board.kicad_pcb')"),
        s("GitBoardDrawn", "__w.click('.frow .fname', 'board.kicad_pcb')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state} in ${Math.round(document.querySelector('c-preview')?.took)} ms: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '40 × 30 mm' && ((c) => { const d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0; for (let i = 0; i < d.length; i += 4) if (d[i] > 150 && d[i + 1] < 90 && d[i + 2] < 90) n++; return n > 500; })(document.querySelector('c-preview canvas'))"),
        s("GitDrawing", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'mark.svg')"),
        s("GitDrawingDrawn", "__w.click('.frow .fname', 'mark.svg')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state}: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '120 × 80'"),
        // a ForgeCAD document, built from itself and the file it names; where
        // the app has no program for that, one line says so over the code
        s("GitForge", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'stand.fg')"),
        s("GitForgeDrawn", "__w.click('.frow .fname', 'stand.fg')", "=((p) => (window.__note = `${p?.dataset.state} in ${Math.round(p?.took)} ms: ${p?.querySelector('.size, .pv-said')?.textContent}`) && (p.dataset.state === 'done' ? p.querySelector('.size').textContent === '60 × 40 × 24 mm' && p.textContent.includes('lid') : p.dataset.state === 'plain' && p.querySelector('.pv-said').textContent === 'This kind of file can\\'t be drawn on this computer yet.' && p.textContent.includes('assembly')))(document.querySelector('c-preview'))"),
        // one that can't be drawn, here or anywhere: why, and its text
        s("GitDamaged", "__w.click('c-repohead .tabs a', 'Code')", "=[...document.querySelectorAll('.tree-card .frow .fname')].some((f) => f.textContent === 'damaged.step')"),
        s("GitDamagedText", "__w.click('.frow .fname', 'damaged.step')", "=document.querySelector('c-preview')?.dataset.state === 'plain' && (window.__note = document.querySelector('c-preview .pv-said')?.textContent) && document.querySelector('c-preview').textContent.includes('ISO-10303-21')"),
        s("GitPartCommits", "__w.click('c-repohead .tabs a', 'Commits')", "=[...document.querySelectorAll('.crow .cmsg')].filter((m) => m.textContent === 'part.stl').length === 2"),
        s("GitPartChanged", "__w.click('.crow .cmsg', 'part.stl')", "=document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 6 mm → 60 × 40 × 18 mm' && [...document.querySelectorAll('c-preview .pv-names span')].map((n) => n.textContent).join() === 'Before,After'"),
        // its header pressed: all of it is seen
        s("GitPartWhole", "document.querySelector('c-preview .pv-path').click()", "=((r) => (window.__note = `${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect())"),
        s("GitPartOverlay", "__w.click('c-preview [role=tab]', 'Overlay')", "=!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved'"),
        // the same in a pull request's files: a part of a STEP file and a
        // board, before and after and as one
        s("GitPartPulls", "__w.world({ gitTaller: 'hedge' }).then(() => __w.click('c-repohead .tabs a', 'Pull requests'))", "=document.querySelector('.trows .empty')?.textContent === 'No open pull requests'"),
        s("GitPartNewPull", "__w.click('.tools a.gbtn', 'New pull request')", "=document.querySelector('#pull-head')?.value === 'taller' && document.querySelector('#pull-base')?.value === 'main'"),
        s("GitPartPullOpened", "__w.type('#pull-title', 'A taller bracket'); __w.click('.talk-form button[type=submit]')", "=document.querySelector('.thead h1, .thead')?.textContent.includes('A taller bracket') && document.querySelector('.tside.merge h2')?.textContent === 'Ready to merge'"),
        s("GitPartPullFiles", "__w.click('.thread-main c-tabs a', 'Files')", "=[...document.querySelectorAll('.pull-file-row .name')].map((n) => n.textContent).join() === 'All 2 files,board.kicad_pcb,bracket.step'"),
        s("GitPartPullBoard", "__w.click('.pull-file-row .name', 'board.kicad_pcb')", "=document.querySelectorAll('.pull-file').length === 1 && ((p) => (window.__note = `${p?.dataset.state}: ${p?.querySelector('.size, .pv-said')?.textContent}`) && p.dataset.state === 'done' && [...p.querySelectorAll('.pv-names span')].map((n) => n.textContent).join() === 'Before,After')(document.querySelector('.pull-file c-preview')) && ((r) => (window.__note += ` ${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect())"),
        s("GitPartPullBoardOverlay", "__w.click('c-preview [role=tab]', 'Overlay')", "=!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved'"),
        s("GitPartPullStep", "__w.click('.pull-file-row .name', 'bracket.step')", "=document.querySelectorAll('.pull-file').length === 1 && ((p) => (window.__note = `${p?.dataset.state}: ${p?.querySelector('.size, .pv-said')?.textContent}`) && (p.dataset.state === 'done' ? p.querySelector('.size').textContent === '60 × 40 × 6 mm → 60 × 40 × 18 mm' && [...p.querySelectorAll('.pv-names span')].map((n) => n.textContent).join() === 'Before,After' : p.dataset.state === 'plain' && p.querySelector('.pv-said').textContent.includes('can\\'t be drawn on this computer yet.')))(document.querySelector('.pull-file c-preview')) && (document.querySelector('c-preview').dataset.state === 'plain' || ((r) => (window.__note += ` ${[r.top, r.bottom, innerHeight].map(Math.round)}`) && r.bottom <= innerHeight && r.top < 130)(document.querySelector('c-preview .pv').getBoundingClientRect()))"),
        still("GitPartPullStepOverlay", "(() => { if (document.querySelector('c-preview').dataset.state === 'done') __w.click('c-preview [role=tab]', 'Overlay'); })()", "=document.querySelector('c-preview').dataset.state === 'plain' || (!document.querySelector('c-preview .pv-keys').hidden && document.querySelector('c-preview .pv-keys').textContent === 'AddedRemoved')", "where this computer can't draw a STEP file, its words stay as they are"),
        // a large repository, never opened here, over 50 Mbit/s and 40 ms away:
        // its files, newest commit and README before its copy is whole
        s("GitLargePushed", "window.__large = null; window.__began = performance.now(); __w.world({ gitLarge: 'workshop' }).then(() => __w.world({ gitBoxRate: 6250000, gitBoxSlow: 40, gitHold: true })).then(() => { window.__large = {}; })", "=window.__large || performance.now() - window.__began > 25000"),
        s("GitLarge", "(function go() { if (!window.__large) return setTimeout(go, 100); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })()", "=[...document.querySelectorAll('.git-home .main-col .repo-row .rname')].some((r) => r.textContent === 'workshop')"),
        s("GitLargeOpened", "__w.openLarge('workshop')", "=(window.__note = `never opened, large: ${JSON.stringify(window.__large)} ms`) && window.__large?.whole === false && Math.max(window.__large.files, window.__large.commit, window.__large.readme) < 5000"),
        // each tab beside Code, the large part still held back
        s("GitLargeTabs", "__w.largeTabs('workshop')", "=(window.__note = `tabs meanwhile: ${JSON.stringify(window.__tabs)}`) && window.__tabs?.whole === false && Object.values(window.__tabs).every((ms) => ms === false || ms >= 0)"),
        // any file is found, and a folder behind the large ones opens
        s("GitLargeFind", "(() => { const i = document.querySelector('.files-pop').parentElement.querySelector('input'); i.value = 'kernel/src/part299'; i.dispatchEvent(new Event('input', { bubbles: true })); __w.world({ gitWhole: 'workshop' }).then((w) => { window.__whole = w.whole; }); })()", "=window.__whole === false && [...document.querySelectorAll('.files-pop a.item')].map((a) => a.textContent).join() === 'crates/kernel/src/part299.rs'"),
        s("GitLargeFolder", "window.__whole = null; __w.click('.tree-card .frow .fname', 'tests'); __w.world({ gitWhole: 'workshop' }).then((w) => { window.__whole = w.whole; })", "=window.__whole === false && [...document.querySelectorAll('.tree-card .frow .fname')].map((f) => f.textContent).join() === '..,shapes' && document.querySelector('.tree-card .last-bar .cmsg')?.textContent === 'Build 0'"),
        s("GitLargeCode", "__w.click('c-repohead .tabs a', 'Code')", "=document.querySelectorAll('.tree-card .frow .fname').length === 9"),
        s("GitLargeModels", "__w.world({ gitBoxRate: 0, gitBoxSlow: 0, gitHold: false }).then(() => __w.click('.tree-card .frow .fname', 'models'))", "=[...document.querySelectorAll('.tree-card .frow .fname')].filter((f) => f.textContent.startsWith('post-')).length === 131"),
        s("GitLargeModel", "__w.click('.tree-card .frow .fname', 'post-130.stl')", "=(window.__note = `${document.querySelector('c-preview')?.dataset.state}: ${document.querySelector('c-preview .size, c-preview .pv-said')?.textContent}`) && document.querySelector('c-preview')?.dataset.state === 'done' && document.querySelector('c-preview .size').textContent === '60 × 40 × 140 mm'"),
        // the account's year again, over all its repositories
        s("GitAccountAll", "__w.click('c-repohead .owner')", "=(window.__note = document.querySelector('.git-profile .year-card')?.textContent.slice(-160)) && (() => { const n = (t) => Number(/^[0-9,]+/.exec(t)?.[0].replaceAll(',', '')), l = [...document.querySelectorAll('.git-profile .year-card .about-line .note')].map((r) => n(r.textContent)); return l.length === 4 && l.reduce((a, b) => a + b, 0) === n(document.querySelector('.git-profile .year-top b').textContent) && !document.querySelector('.git-profile .year-card p.note'); })()"),
        s("StateClockWrong", "__w.world({ offline: false, clockWrong: true }).then(async () => (await import('./app.js')).refresh())", "=document.querySelector('#offline:not([hidden])')?.textContent.includes('clock is wrong')"),
        s("StateClockRight", "__w.world({ clockWrong: false }).then(async () => (await import('./app.js')).refresh())", "=document.querySelector('#offline').hidden"),
    ]
}

fn phone() -> Vec<Step> {
    vec![
        s("PhoneGit", "__w.home('Git')", ".git-home .member-row"),
        s("PhoneGitRepo", "__w.click('.member-row', 'ann/recipes')", "=document.querySelector('c-header').classList.contains('sub') && document.querySelector('.readme .md h1')?.textContent === 'recipes'"),
        s("PhoneGitBack", "__w.click('c-header .home')", "=document.querySelector('.git-home .member-row') && !document.querySelector('c-header').classList.contains('sub')"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "git" | "git_save" => git(args["action"].clone(), args["space"].as_str()).inspect_err(|e| {
            *GIT_ERROR.lock().unwrap_or_else(|p| p.into_inner()) = Some(e.clone());
        }),
        _ => Err(NOT_MINE.into()),
    }
}

// what the real app answers from the device alone (from_device in walk.rs)
fn on_device(command: &str, what: &str) -> bool {
    match command {
        "git" => what == "repos",
        _ => false,
    }
}

// what a step sets of the made-up world
fn set(value: &Value) -> Result<Option<Value>, String> {
    // every request to the git world's boxes this slow
    if let Some(ms) = value["gitBoxSlow"].as_u64() {
        commonty_app_git::gitworld::BOX_MS.store(ms, std::sync::atomic::Ordering::Relaxed);
    }
    // the app started again: nothing of Git's kept in memory
    if value["gitCold"].as_bool() == Some(true) {
        commonty_git::app::forget_all(u64::MAX);
    }
    // stock git pushes through the walk's own agent, as through the app's
    if let Some(repo) = value["gitPush"].as_str() {
        walk_git()?.push_example(repo)?;
        commonty_git::app::tell_moved(repo);
    }
    if let Some(repo) = value["gitBranch"].as_str() {
        walk_git()?.push_branch(repo, "beans")?;
        commonty_git::app::tell_moved(repo);
    }
    if let Some(repo) = value["gitPart"].as_str() {
        walk_git()?.push_part(repo)?;
        commonty_git::app::tell_moved(repo);
    }
    if let Some(repo) = value["gitTaller"].as_str() {
        walk_git()?.push_taller(repo, "taller")?;
        commonty_git::app::tell_moved(repo);
    }
    // a large one, with 5000 commits and 131 models kept as Git LFS objects; WALK_GIT_MB
    // makes it as large as people have
    if let Some(repo) = value["gitLarge"].as_str() {
        let mb = std::env::var("WALK_GIT_MB").ok().and_then(|m| m.parse().ok()).unwrap_or(24);
        let began = std::time::Instant::now();
        walk_git()?.push_large(repo, mb, 5000, 131)?;
        eprintln!("walk:   {repo}: {mb} MB and 131 models pushed in {} s", began.elapsed().as_secs());
        commonty_git::app::tell_moved(repo);
    }
    // bytes a second the git world's boxes send together
    if let Some(rate) = value["gitBoxRate"].as_u64() {
        commonty_app_git::gitworld::BOX_RATE.store(rate, std::sync::atomic::Ordering::Relaxed);
    }
    // the large part of what is read held back, until it is let go
    if let Some(on) = value["gitHold"].as_bool() {
        use commonty_app_git::gitworld::BOX_GATE;
        if on { BOX_GATE.shut(commonty_git::early::MOST) } else { BOX_GATE.open() }
    }
    // whether this device has the whole copy
    if let Some(repo) = value["gitWhole"].as_str() {
        return Ok(Some(json!({ "whole": !walk_git()?.local().cold(repo) })));
    }
    Ok(None)
}

// Git: the member's own repositories are real ones, made by the app in the
// walk's own folder and pushed to by stock git (a step asks); other
// members' public repositories are made up here, as the site would answer

// the walk's own git world, made at the first ask, in the walk's own HOME
pub(super) fn walk_git() -> Result<&'static commonty_app_git::gitworld::World, String> {
    static WORLD_GIT: std::sync::OnceLock<commonty_app_git::gitworld::World> = std::sync::OnceLock::new();
    if let Some(w) = WORLD_GIT.get() {
        return Ok(w);
    }
    #[cfg(target_os = "android")]
    let home = commonty_app_device::android::files_dir().ok_or("no folder of the app's")?.join("walk-home");
    #[cfg(not(target_os = "android"))]
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from).unwrap_or_else(std::env::temp_dir);
    let w = commonty_app_git::gitworld::World::at(&home.join("gitworld"), "david")?;
    Ok(WORLD_GIT.get_or_init(|| w))
}

pub(super) fn git(action: Value, space: Option<&str>) -> Result<Value, String> {
    let a = commonty_app_git::git::action(action)?;
    let picked = world().space.clone();
    if space.or(picked.as_deref()).is_some_and(|s| !s.is_empty()) && !matches!(&a, commonty_git::app::Action::Public { .. }) {
        return match a {
            commonty_git::app::Action::Repos | commonty_git::app::Action::Refresh { repo: None } => Ok(json!([])),
            commonty_git::app::Action::Search { .. } | commonty_git::app::Action::SearchCode { .. } => Ok(json!({"total":0,"page":1,"hits":[],"facets":{}})),
            _ => Err("no such repository in this walk space".into()),
        };
    }
    // as in the app: the home list and a repository's pages answer from
    // what the device kept, before the client is asked for
    if !matches!(a, commonty_git::app::Action::Public { .. }) {
        let w = walk_git()?;
        // counted behind the page in the app, and here before it is asked again
        if let commonty_git::app::Action::About { repo, reference } = &a {
            let _ = w.local().count_about(repo, reference.as_deref());
        }
        if let Some(answer) = commonty_app_git::git::before_client(&w.local(), &a) {
            return answer;
        }
    }
    // reads answer from the device's copies; a fresh look, the site and
    // every change wait on the network, and fail without one
    let network = matches!(a, commonty_git::app::Action::Refresh { .. } | commonty_git::app::Action::Public { .. }) || commonty_app_git::git::changes(&a);
    let (slow, offline) = { let w = world(); (w.git_slow_ms, w.offline) };
    if network && slow > 0 {
        std::thread::sleep(Duration::from_millis(slow));
    }
    if network && offline {
        return Err("the boxes did not answer".into());
    }
    match a {
        commonty_git::app::Action::Public { path, query } => site(&path, &query),
        commonty_git::app::Action::PublicSave { name, .. } => crate::walk_save::save(&name, b"%PDF- soups", "GitSaveDialog"),
        // counted behind the answer, as the app does (git.rs, count_behind)
        commonty_git::app::Action::Activity => {
            let w = walk_git()?;
            let said = w.run(commonty_git::app::Action::Activity)?;
            let left: Vec<String> = said["repos"].as_array().into_iter().flatten().filter(|r| r["counting"] == true).filter_map(|r| r["name"].as_str().map(String::from)).collect();
            std::thread::spawn(move || {
                for repo in left {
                    if let Err(e) = w.local().count_about(&repo, None) {
                        eprintln!("walk: git: {repo} not counted: {e}");
                    }
                }
            });
            Ok(said)
        }
        a => {
            let w = walk_git()?;
            let listed = matches!(a, commonty_git::app::Action::Refresh { repo: None });
            let said = w.first(&a, |copy| { std::thread::spawn(copy); }).unwrap_or_else(|| w.run(a));
            // the first copies behind the list, as the app makes them (git.rs, copies_behind)
            if listed {
                std::thread::spawn(move || w.copies());
            }
            said
        }
    }
}

pub(super) fn member_repo(owner: &str, name: &str, about: &str, lang: &str, ago: u64) -> Value {
    json!({ "owner": owner, "name": name, "description": about, "topics": [], "defaultBranch": "main", "public": true,
        "updated": now() - ago, "branches": 1, "tags": 0, "cloneUrl": format!("https://git.commonty.org/{owner}/{name}.git"),
        "conflicts": [], "language": lang, "commits": 3 })
}

pub(super) fn members() -> Vec<Value> {
    vec![
        member_repo("ann", "recipes", "Family recipes, one Markdown file each.", "Markdown", 86400),
        member_repo("sam", "home-assistant", "Automations for the house.", "YAML", 3 * 86400),
        member_repo("ann", "garden-planner", "Where and when to plant.", "Rust", 7 * 86400),
    ]
}

pub(super) fn person(name: &str, ago: u64) -> Value {
    json!({ "name": name, "email": format!("{name}@commonty.org"), "time": now() - ago })
}

// other members' public repositories, as the site answers for them
pub(super) fn site(path: &str, q: &std::collections::BTreeMap<String, String>) -> Result<Value, String> {
    let parts: Vec<&str> = path.split('/').collect();
    let hits = |list: Vec<Value>| {
        let mut owners = serde_json::Map::new();
        let mut langs = serde_json::Map::new();
        for r in &list {
            let o = r["owner"].as_str().unwrap_or_default().to_string();
            owners.insert(o.clone(), json!(owners.get(&o).and_then(Value::as_u64).unwrap_or(0) + 1));
            let l = r["language"].as_str().unwrap_or_default().to_string();
            langs.insert(l.clone(), json!(langs.get(&l).and_then(Value::as_u64).unwrap_or(0) + 1));
        }
        json!({ "total": list.len(), "page": 1, "hits": list, "facets": { "owners": owners, "languages": langs } })
    };
    let commit = json!({ "id": "a1b2c3d4".repeat(5), "summary": "Pea soup, the winter one", "author": person("ann", 86400), "committer": person("ann", 86400), "parents": [] });
    match parts.as_slice() {
        ["search", "repos"] => {
            let words: Vec<String> = q.get("q").map(|s| s.to_lowercase()).unwrap_or_default().split_whitespace().map(String::from).collect();
            let found = members()
                .into_iter()
                .filter(|r| words.iter().all(|w| format!("{} {}", r["name"], r["description"]).to_lowercase().contains(w.as_str())))
                .collect();
            Ok(hits(found))
        }
        ["search", "code"] => Ok(json!({ "total": 0, "page": 1, "hits": [], "facets": { "owners": {}, "languages": {} } })),
        ["users", o, "repos"] => Ok(json!(members().into_iter().filter(|r| r["owner"] == *o).collect::<Vec<_>>())),
        ["repos", o, r, rest @ ..] => {
            let repo = members().into_iter().find(|x| x["owner"] == *o && x["name"] == *r).ok_or("Not found")?;
            let readme = json!({ "ref": "main", "commit": commit["id"], "path": "README.md", "id": "e".repeat(40), "size": 40,
                "binary": false, "truncated": false, "text": format!("# {r}\n\n{}\n", repo["description"].as_str().unwrap_or_default()), "language": "Markdown" });
            match rest {
                [] => Ok(repo),
                ["branches"] => Ok(json!([{ "name": "main", "commit": commit, "conflictOf": null }])),
                ["tree"] => Ok(json!({ "ref": "main", "commit": commit["id"], "path": "", "entries": [
                    { "name": "README.md", "path": "README.md", "kind": "file", "mode": "100644", "id": "e".repeat(40), "size": 40 }] })),
                ["readme"] | ["blob"] => Ok(readme),
                ["last"] => Ok(json!({ "README.md": commit })),
                ["paths"] => Ok(json!(["README.md"])),
                ["runs"] => Ok(json!({ "schema": 1, "runs": [] })),
                ["releases"] => Ok(json!({ "schema": 1, "releases": [{ "tag": "v1.0", "commit": commit["id"], "name": "Winter",
                    "notes": "Soups for the cold months.", "prerelease": false, "created": now() - 86400,
                    "assets": [{ "name": "recipes.pdf", "oid": "f".repeat(64), "size": 81_920, "url": format!("https://git.invalid/{o}/{r}.git/info/lfs/objects/{}", "f".repeat(64)) }] }] })),
                ["packages"] => Ok(json!({ "schema": 1, "packages": [{ "kind": "npm", "name": "@ann/soups", "version": "1.0.0", "published": now() - 86400,
                    "files": [{ "name": "soups-1.0.0.tgz", "oid": "e".repeat(64), "size": 2_048, "url": null }] }] })),
                ["commits"] => Ok(json!({ "commits": [commit], "next": null })),
                ["commit", _] => Ok(json!({ "commit": { "message": "Pea soup, the winter one", "id": commit["id"], "summary": commit["summary"],
                    "author": commit["author"], "committer": commit["committer"], "parents": [] }, "files": [], "truncated": false })),
                _ => Err("Not found".into()),
            }
        }
        _ => Err("Not found".into()),
    }
}
// the last error Git gave the walk's page, for a step that did not hold
pub(super) static GIT_ERROR: Mutex<Option<String>> = Mutex::new(None);

// Git opened from Home, timed until its list of repositories shows
pub(super) const GIT_HOME_TIMED: &str = "(() => { window.__homeMs = -1; const t = performance.now(); __w.click('.home-page .app', 'Git'); const tick = () => { if (document.querySelector('.git-home .main-col .repo-row')) window.__homeMs = performance.now() - t; else if (performance.now() - t < 5000) requestAnimationFrame(tick); }; tick(); })()";

// the app started again, as far as Git goes: nothing kept in memory or in
// the page, then Git's home, which takes its fresh look of the list
pub(super) const GIT_COLD: &str = "__w.world({ gitCold: true }).then(() => { window.dispatchEvent(new CustomEvent('commonty-git-forget')); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'Git'), 300); })";
