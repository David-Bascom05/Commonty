//! The walk's steps of ai, and what its made-up account answers them.
//! Seconds: 90
use super::*;

pub(super) const PART: Part = Part {
    desktop: &[(1000, desktop)],
    answers,
    ..Part::NONE
};

fn desktop() -> Vec<Step> {
    vec![
        // Games (docs/design/games.md, The Games screen): David's targets, failing in the walk.
        // The library painted within 100 ms of the tap, from what the app carries: every
        // game its name on a coloured tile, never a blank grid
        // AI (docs/design/ai.md): the app's own screens, on made-up chats and a made-up provider
        // Nothing to answer at first: a provider key is asked for, and nothing to download
        s("AiHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('.ai-start h1')?.textContent === 'Add a provider key' && document.querySelector('.ai-start .ai-keysat').textContent === 'Get a key at platform.claude.com. A Claude plan does not include one.' && !/download|GB/i.test(document.querySelector('.ai-page').textContent)"),
        s("AiKeyWhere", "(() => { const p = document.querySelector('.ai-start select'); p.value = 'mistral'; p.dispatchEvent(new Event('change', { bubbles: true })); })()", "=document.querySelector('.ai-start .ai-keysat')?.textContent === 'Get a key at console.mistral.ai.'"),
        // added, the page is ready to be typed in
        s("AiReady", "(() => { const p = document.querySelector('.ai-start select'); p.value = 'anthropic'; p.dispatchEvent(new Event('change', { bubbles: true })); __w.type('.ai-start input[type=password]', 'made-up-key'); __w.click('.ai-start c-button button', 'Add key'); })()", "=document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-pick select').selectedOptions[0]?.textContent === 'claude-opus-5-5 · Anthropic'"),
        // a model on this computer is in its settings: the quick one first
        s("AiModels", "__w.click('.ai-side c-sidenav button', 'Settings')", "=[...document.querySelectorAll('.ai-model c-row .title')].map((t) => t.firstChild.textContent).join() === 'Qwen3.5 2B,Qwen3.5 4B' && [...document.querySelectorAll('.ai-model .meta')].map((t) => t.textContent).join() === '1.3 GB · Apache-2.0,2.7 GB · Apache-2.0 · Better answers, half as fast · 1.5 GB more free space needed'"),
        s("AiDownload", "__w.click('.ai-model .act', 'Download')", "=document.querySelector('.ai-model .ai-progress')?.value > 0 && [...document.querySelectorAll('.ai-model .act')].map((b) => b.textContent).join() === 'Pause' && / of 1\\.3 GB/.test(document.querySelector('.ai-model .meta').textContent) && document.querySelector('c-toggle button[aria-label=\"Use AI\"]').ariaChecked === 'true'"),
        s("AiPaused", "setTimeout(() => __w.click('.ai-model .act', 'Pause'), 600)", "=[...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Remove,Resume' && document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB of 1.3 GB')"),
        // what came of it is the person's to free, and it can be asked for again
        s("AiPartRemoveAsk", "__w.click('.ai-model .act', 'Remove')", "=document.querySelector('.c-popup h2')?.textContent === 'Remove Qwen3.5 2B?' && document.querySelector('.c-popup').textContent.includes('640.4 MB on this device is freed.')"),
        s("AiPartRemoved", "__w.click('.c-popup .c-btn', 'Remove')", "=!document.querySelector('.c-popup') && document.querySelector('.ai-model .meta').textContent === '1.3 GB · Apache-2.0' && [...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Download'"),
        s("AiDownloadAgain", "__w.click('.ai-model .act', 'Download')", "=document.querySelector('.ai-model .ai-progress')?.value > 0"),
        s("AiPausedAgain", "(() => { const t = setInterval(() => { if (document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB')) { clearInterval(t); __w.click('.ai-model .act', 'Pause'); } }, 50); })()", "=[...document.querySelector('.ai-model').querySelectorAll('.act')].map((b) => b.textContent).join() === 'Remove,Resume' && document.querySelector('.ai-model .meta').textContent.startsWith('640.4 MB of 1.3 GB')"),
        s("AiDownloaded", "__w.click('.ai-model .act', 'Resume')", "=document.querySelector('.ai-model .act')?.textContent === 'Remove' && !document.querySelector('.ai-progress')"),
        // what is typed is there again: after another screen, and after a lock with the last keys just pressed
        s("AiTyped", "__w.click('.ai-side c-sidenav button', 'New chat'); setTimeout(() => { __w.type('.ai-composer textarea', 'How do I hang'); __w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300); }, 400)", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang' && document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-pick select').selectedOptions[0]?.textContent === 'Qwen3.5 2B · this device' && document.querySelector('.ai-attach').hidden"),
        s("AiTypedLock", "__w.type('.ai-composer textarea', 'How do I hang a shelf?'); __w.menu('Lock')", "=document.querySelector('.locked c-pin#pin, .locked c-button') && !document.body.textContent.includes('Kettle')"),
        // nothing of the person's is left in the page meanwhile
        s("AiForgotten", "import('./screens/ai/state.js').then((m) => { window.__ai = [m.ai.state, m.ai.chats, m.ai.opened.size, m.ai.live.size]; })", "=window.__ai?.join() === ',,0,0'"),
        s("AiTypedKept", "__w.world({ updateReady: false }); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => __w.click('.home-page .app', 'AI'), 600)", "=document.querySelector('.ai-composer textarea')?.value === 'How do I hang a shelf?'"),
        // an answer comes word by word; what is typed under it meanwhile stays
        s("AiWriting", "__w.click('.ai-send button'); setTimeout(() => __w.type('.ai-composer textarea', 'And a mirror?'), 700)", "=document.querySelector('[data-live] .ai-text')?.textContent.startsWith('Measure') && document.querySelector('.ai-send button').ariaLabel === 'Stop' && document.activeElement === document.querySelector('.ai-composer textarea') && document.querySelector('.ai-you').textContent === 'How do I hang a shelf?' && document.querySelector('.ai-side [aria-selected=true] .label').textContent === 'How do I hang a shelf?'"),
        s("AiWritingLock", "window.__cut = document.querySelector('[data-live] .ai-text').textContent.length; __w.menu('Lock')", "=document.querySelector('.locked c-pin#pin, .locked c-button') && window.__cut > 0"),
        // cut by the lock, it goes on where it was, and says at its end what answered
        s("AiWentOn", "__w.world({ updateReady: false }); __w.type('#pin input', '123456'); __w.click('.locked c-button button'); setTimeout(() => __w.click('.home-page .app', 'AI'), 600); setTimeout(() => __w.click('.ai-recents button', 'How do I hang a shelf?'), 1200)", "=document.querySelector('.ai-answer .ai-text')?.textContent.startsWith('Measure the shelf twice') && document.querySelector('.ai-answer .ai-text').textContent.endsWith('tighten both.') && document.querySelectorAll('.ai-answer').length === 1 && document.querySelector('.ai-where')?.textContent === 'This device · Qwen3.5 2B' && document.querySelector('.ai-composer textarea').value === 'And a mirror?'"),
        s("AiChat", "__w.click('.ai-recents button', 'Kettle descaling')", "=[...document.querySelectorAll('.ai-answer')].some((a) => a.textContent.includes('vinegar')) && document.querySelector('.ai-composer textarea').value === ''"),
        s("AiEdit", "document.querySelector('.ai-you .ai-edit button').click()", "=document.querySelector('.ai-composer textarea').value === document.querySelector('.ai-you').firstChild.textContent && document.activeElement === document.querySelector('.ai-composer textarea')"),
        s("AiDeleteAsk", "__w.click('.ai-head c-iconbutton button')", "=document.querySelector('.c-popup h2')?.textContent === 'Delete this chat?'"),
        s("AiDeleted", "__w.click('.c-popup .c-btn.danger')", "=!document.querySelector('.c-popup') && [...document.querySelectorAll('.ai-recents .label')].map((a) => a.textContent).join() === 'How do I hang a shelf?,Trip to Lisbon'"),
        // its settings, and nothing offered that does not work yet
        s("AiSettings", "__w.click('.ai-side c-sidenav button', 'Settings')", "=[...document.querySelectorAll('.ai-main .sect h2')].map((h) => h.textContent).join() === 'AI,Models on this device,Provider keys,Programs on this computer' && !/Connectors|MCP|Skills|Run code|Images/.test(document.querySelector('.ai-page').textContent)"),
        s("AiAddKey", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.textContent.startsWith('Add a key')).querySelector('.act').click()", "=document.querySelector('.c-popup c-field input[type=password]') && document.querySelector('.c-popup c-field[hidden]')"),
        s("AiAddKeyClosed", "__w.click('.c-popup c-button button', 'Cancel')", "=!document.querySelector('.c-popup')"),
        s("AiPrograms", "document.querySelector('c-toggle button[aria-label=\"Let programs use AI\"]').click()", "=[...document.querySelectorAll('.ai-main c-row .meta')].some((m) => m.textContent === 'http://127.0.0.1:41414/v1')"),
        s("AiProgramKey", "[...document.querySelectorAll('.ai-main c-row')].find((r) => r.textContent.startsWith('Add a program')).querySelector('.act').click(); setTimeout(() => { __w.type('.c-popup c-field input', 'Notes'); __w.click('.c-popup c-button button', 'Make key'); }, 300)", "=document.querySelector('.c-popup h2')?.textContent === 'Key for Notes' && [...document.querySelectorAll('.c-popup c-codebox code')].map((c) => c.textContent.slice(0, 7)).join() === 'ck-aaaa,http://'"),
        s("AiOff", "__w.click('.c-popup c-button button', 'Done'); setTimeout(() => document.querySelector('c-toggle button[aria-label=\"Use AI\"]').click(), 300)", "=document.querySelector('c-toggle button[aria-label=\"Use AI\"]')?.ariaChecked === 'false'"),
        s("AiOffHome", "__w.click('c-header .home'); setTimeout(() => __w.click('.home-page .app', 'AI'), 300)", "=document.querySelector('.ai-start h1')?.textContent === 'AI is off' && document.querySelector('.ai-start c-button button')?.textContent === 'Turn on AI'"),
    ]
}

fn answers(command: &str, args: &Value) -> Result<Value, String> {
    match command {
        "ai" => crate::walk_ai::ai(&args["action"]),
        _ => Err(NOT_MINE.into()),
    }
}
