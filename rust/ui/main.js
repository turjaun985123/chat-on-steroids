// Chat On Steroids (Rust + Tauri) — shell UI.
// Talks to the Rust shell only through Tauri commands; all state and
// all permission decisions live in cos-core / cos-mcp on the Rust side.
const invoke = window.__TAURI__ ? window.__TAURI__.core.invoke : null;
const $ = (id) => document.getElementById(id);

function note(el, text) { el.textContent = text; }

// ---- Tabs ------------------------------------------------------------
for (const btn of document.querySelectorAll('#tabs button')) {
  btn.addEventListener('click', () => {
    document.querySelectorAll('#tabs button').forEach((b) => b.classList.toggle('active', b === btn));
    document.querySelectorAll('[data-panel]').forEach((p) => { p.hidden = p.dataset.panel !== btn.dataset.tab; });
  });
}

// ---- i18n ------------------------------------------------------------
function applyLang(lang) {
  const all = window.LOCALES || {};
  const dict = all[lang] || all.en;
  const fallback = all.en || {};
  document.documentElement.lang = lang;
  for (const el of document.querySelectorAll('[data-i18n]')) {
    const key = el.dataset.i18n;
    const value = dict[key] || fallback[key];
    if (value) el.textContent = value;
  }
  for (const el of document.querySelectorAll('[data-i18n-ph]')) {
    const key = el.dataset.i18nPh;
    const value = dict[key] || fallback[key];
    if (value) el.placeholder = value;
  }
}
$('lang').addEventListener('change', () => applyLang($('lang').value));

// ---- Projects & chats --------------------------------------------------
async function refreshProjects() {
  const list = $('projects');
  const select = $('chat-project');
  list.innerHTML = ''; select.innerHTML = '';
  if (!invoke) { list.innerHTML = '<li>(open inside the Tauri app)</li>'; return; }
  const projects = await invoke('list_projects');
  if (projects.length === 0) list.innerHTML = '<li>No projects yet.</li>';
  for (const p of projects) {
    const li = document.createElement('li');
    li.textContent = `${p.name} — ${p.root}`;
    list.appendChild(li);
    const opt = document.createElement('option');
    opt.value = p.id; opt.textContent = p.name;
    select.appendChild(opt);
  }
  await refreshChats();
}

async function refreshChats() {
  const select = $('chat-select');
  select.innerHTML = '';
  if (!invoke) return;
  const projectId = $('chat-project').value;
  if (!projectId) return;
  const chats = await invoke('list_chats', { projectId });
  for (const c of chats) {
    const opt = document.createElement('option');
    opt.value = c.id;
    opt.textContent = c.model ? `${c.title} (${c.model})` : c.title;
    opt.dataset.model = c.model || '';
    select.appendChild(opt);
  }
  await refreshTurns();
}

let highlightSet = new Set();
let bookmarkSet = new Set();

function renderTurns(turns) {
  const box = $('turns');
  box.innerHTML = '';
  for (const t of turns) {
    const div = document.createElement('div');
    div.className = `turn ${String(t.role).toLowerCase()}`;
    if (highlightSet.has(t.index)) div.style.outline = '2px solid #b7410e';
    const who = document.createElement('div');
    who.className = 'who';
    who.textContent = t.tool_name ? `${t.role} · ${t.tool_name}` : String(t.role);
    const star = document.createElement('button');
    star.textContent = bookmarkSet.has(t.index) ? '★' : '☆';
    star.title = 'Bookmark this turn';
    star.addEventListener('click', async () => {
      if (!invoke) return;
      const chatId = $('chat-select').value;
      bookmarkSet = new Set(await invoke('toggle_chat_bookmark', { chatId, index: t.index }));
      await refreshTurns();
    });
    who.append(' ', star);
    const body = document.createElement('div');
    body.textContent = t.text;
    div.append(who, body);
    box.appendChild(div);
  }
  box.scrollTop = box.scrollHeight;
}

async function refreshTurns() {
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) { renderTurns([]); return; }
  bookmarkSet = new Set(await invoke('list_chat_bookmarks', { chatId }));
  renderTurns(await invoke('list_turns', { chatId }));
}

$('chat-search').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  const hits = await invoke('search_chat_turns', { chatId, query: $('search-q').value });
  highlightSet = new Set(hits);
  note($('search-count'), hits.length ? `${hits.length} match(es)` : 'no matches');
  await refreshTurns();
});

$('btn-export-html').addEventListener('click', async () => {
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  const title = $('chat-select').selectedOptions[0]?.textContent || 'Chat';
  note($('chat-output'), await invoke('export_chat_html', { chatId, title }));
});

// ---- Files dock ------------------------------------------------------------
$('files-open').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const path = $('files-path').value;
  const text = await callToolText('fs_list', { path });
  const list = $('files-list');
  list.innerHTML = '';
  if (text.startsWith('ERROR')) { note($('files-content'), text); return; }
  for (const line of text.split('\n').filter(Boolean)) {
    const li = document.createElement('li');
    const isDir = line.startsWith('[dir]');
    li.textContent = line;
    if (!isDir) {
      li.style.cursor = 'pointer';
      li.title = 'Click to read';
      li.addEventListener('click', async () => {
        const name = line.replace(/^\[file\]\s*/, '').split(' (')[0];
        note($('files-content'), await callToolText('fs_read_range', { path: `${path}/${name}`, limit: 200 }));
      });
    }
    list.appendChild(li);
  }
});

$('add-project').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('add_project', {
    project: { id: `p-${Date.now()}`, name: $('p-name').value, root: $('p-root').value, context_folders: [] },
  });
  await refreshProjects();
});

$('chat-project').addEventListener('change', refreshChats);
$('chat-select').addEventListener('change', refreshTurns);

$('add-chat').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const projectId = $('chat-project').value;
  if (!projectId) return;
  const model = $('c-model').value.trim();
  await invoke('add_chat', {
    chat: {
      id: `c-${Date.now()}`, project_id: projectId, title: $('c-title').value,
      model: model || null, effort: null,
    },
  });
  await refreshChats();
});

$('composer').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  const model = $('chat-select').selectedOptions[0]?.dataset.model || 'default';
  const turns = await invoke('record_turn', {
    chatId, role: $('composer-role').value, text: $('composer-text').value, model,
  });
  $('composer-text').value = '';
  renderTurns(turns);
});

$('btn-summarize').addEventListener('click', async () => {
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  note($('chat-output'), await invoke('summarize_chat', { chatId, maxSentences: 5 }));
});

$('btn-export').addEventListener('click', async () => {
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  const title = $('chat-select').selectedOptions[0]?.textContent || 'Chat';
  note($('chat-output'), await invoke('export_chat_markdown', { chatId, title }));
});

// ---- Grants & access check --------------------------------------------
async function refreshGrants() {
  const list = $('grants');
  list.innerHTML = '';
  if (!invoke) return;
  const grants = await invoke('list_grants');
  if (grants.length === 0) list.innerHTML = '<li>No folders approved yet.</li>';
  for (const g of grants) {
    const li = document.createElement('li');
    const perms = ['read', g.can_write && 'write', g.can_execute && 'execute'].filter(Boolean).join(' + ');
    li.textContent = `${g.root} — ${perms}`;
    list.appendChild(li);
  }
}

$('grant').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('grant_folder', {
    root: $('g-root').value,
    canWrite: $('g-write').checked,
    canExecute: $('g-exec').checked,
  });
  await refreshGrants();
});

$('check').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const ok = await invoke('check_access', { path: $('c-path').value, write: false });
  note($('check-result'), ok ? 'Allowed — inside an approved folder.' : 'Denied — outside every approved folder.');
});

// ---- Tool tester --------------------------------------------------------
$('tool').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  let args = {};
  try { args = JSON.parse($('t-args').value || '{}'); }
  catch (err) { note($('tool-result'), `Bad JSON: ${err.message}`); return; }
  const raw = await invoke('call_tool', { name: $('t-name').value, arguments: args });
  try {
    const parsed = JSON.parse(raw);
    const text = parsed.result?.content?.[0]?.text ?? raw;
    note($('tool-result'), (parsed.result?.isError ? 'ERROR: ' : '') + text);
  } catch { note($('tool-result'), raw); }
});

// ---- Terminal dock -------------------------------------------------------
let termSession = null;
async function callToolText(name, args) {
  const raw = await invoke('call_tool', { name, arguments: args });
  const parsed = JSON.parse(raw);
  const text = parsed.result?.content?.[0]?.text ?? raw;
  return parsed.result?.isError ? `ERROR: ${text}` : text;
}

$('term-open').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  termSession = await callToolText('term_open', { cwd: $('term-cwd').value });
  note($('term-output'), termSession.startsWith('ERROR') ? termSession : `Terminal ${termSession} open.`);
});

$('term-exec').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke || !termSession || termSession.startsWith('ERROR')) return;
  const out = await callToolText('term_exec', { session: termSession, command: $('term-cmd').value });
  $('term-cmd').value = '';
  note($('term-output'), out);
});

// ---- Workers --------------------------------------------------------------
async function refreshWorkers() {
  const list = $('workers');
  list.innerHTML = '';
  if (!invoke) return;
  const workers = await invoke('list_workers');
  if (workers.length === 0) list.innerHTML = '<li>No workers yet.</li>';
  for (const w of workers) {
    const li = document.createElement('li');
    li.textContent = `${w.name} — ${w.status}${w.summary ? `: ${w.summary.split('\n')[0]}` : ''}`;
    list.appendChild(li);
  }
}

$('add-worker').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const commands = $('w-commands').value.split(';').map((s) => s.trim()).filter(Boolean);
  await invoke('add_worker', { name: $('w-name').value, brief: $('w-brief').value, commands });
  await refreshWorkers();
});

$('run-workers').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const n = await invoke('run_workers', { cwd: $('w-cwd').value });
  note($('workers-status'), `Ran ${n} worker(s).`);
  await refreshWorkers();
});

// ---- Compact ---------------------------------------------------------------
$('compact').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const json = await invoke('compact_chat', { chatId: $('cp-chat').value, summary: $('cp-summary').value });
  note($('compact-result'), json);
});

// ---- Notifications -----------------------------------------------------------
$('ntfy').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('configure_ntfy', { topic: $('n-topic').value });
  note($('notify-result'), 'ntfy channel set.');
});

$('telegram').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('configure_telegram', { botToken: $('tg-token').value, chatId: $('tg-chat').value });
  note($('notify-result'), 'Telegram channel set (token kept in memory only).');
});

$('notify-test').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const results = await invoke('send_notification', { title: $('nt-title').value, body: '' });
  note($('notify-result'), results.join(' · '));
});

$('pairing').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const code = await invoke('pairing_code');
  note($('pairing-code'), `Send this code to your bot: ${code}`);
});

// ---- Catalog ------------------------------------------------------------------
$('catalog').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const dir = $('cat-dir').value;
  const [plugins, skills, pets] = await Promise.all([
    invoke('list_plugins', { dir }), invoke('list_skills', { dir }), invoke('list_pets', { dir }),
  ]);
  const lines = [
    `Plugins: ${plugins.map((p) => `${p.name} (${p.tools.join(', ') || 'no tools'})`).join(' · ') || 'none'}`,
    `Skills: ${skills.map((s) => s.name).join(' · ') || 'none'}`,
    `Pets: ${pets.map((p) => `${p.name} (${p.frames} frames)`).join(' · ') || 'none'}`,
  ];
  note($('catalog-result'), lines.join('\n'));
});

$('tg-poll').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const lines = await invoke('telegram_poll_once');
  note($('tg-poll-result'), lines.length ? lines.join('\n') : '(no new commands)');
});

$('notify-settings').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('set_notify_details', { include: $('set-details').checked });
  note($('notify-result'), 'Notification settings saved.');
});

$('remote-test').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  note($('remote-result'), await invoke('remote_command_parse', { text: $('remote-input').value }));
});

$('tunnel-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const cmd = await invoke('tunnel_command', { kind: $('tunnel-kind').value, port: Number($('tunnel-port').value) });
  note($('tunnel-result'), `${cmd}\nThen give ChatGPT the tunnel URL + /mcp`);
});

$('turn-diff').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const chatId = $('chat-select').value;
  if (!chatId) return;
  note($('diff-output'), await invoke('turn_diff', {
    chatId,
    index: Number($('diff-index').value),
    newText: $('diff-text').value,
  }));
});

$('btn-diag').addEventListener('click', async () => {
  if (!invoke) return;
  note($('diag-output'), await invoke('diagnostics_report'));
});

$('plan-form').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  note($('plan-output'), await invoke('page_plan', { prompt: $('plan-prompt').value }));
});

$('btn-update').addEventListener('click', async () => {
  if (!invoke) return;
  note($('update-result'), await invoke('check_update'));
});

$('skill-invoke').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const dir = $('cat-dir').value;
  if (!dir) { note($('skill-result'), 'Scan a directory first.'); return; }
  note($('skill-result'), await invoke('invoke_skill', { dir, name: $('sk-name').value }));
});

// ---- Usage ----------------------------------------------------------------------
$('btn-usage').addEventListener('click', async () => {
  if (!invoke) return;
  const report = JSON.parse(await invoke('usage_report'));
  note($('usage-summary'),
    `Recorded turns: ${report.turns} · estimated tokens in: ${report.input_tokens} · out: ${report.output_tokens} (chars/4 estimate)`);
  note($('usage-csv'), report.csv);
});

applyLang('en');
refreshProjects();
refreshGrants();
refreshWorkers();
