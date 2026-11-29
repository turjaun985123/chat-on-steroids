// Chat On Steroids (Rust + Tauri) — shell UI.
// Talks to the Rust shell only through Tauri commands; all state and
// all permission decisions live in cos-core / cos-mcp on the Rust side.
const invoke = window.__TAURI__ ? window.__TAURI__.core.invoke : null;
const $ = (id) => document.getElementById(id);

function note(el, text) { el.textContent = text; }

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
  const list = $('chats');
  list.innerHTML = '';
  if (!invoke) return;
  const projectId = $('chat-project').value;
  if (!projectId) { list.innerHTML = '<li>No project selected.</li>'; return; }
  const chats = await invoke('list_chats', { projectId });
  if (chats.length === 0) list.innerHTML = '<li>No chats in this project yet.</li>';
  for (const c of chats) {
    const li = document.createElement('li');
    li.textContent = c.model ? `${c.title} (${c.model})` : c.title;
    list.appendChild(li);
  }
}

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

$('add-project').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  await invoke('add_project', {
    project: { id: `p-${Date.now()}`, name: $('p-name').value, root: $('p-root').value, context_folders: [] },
  });
  await refreshProjects();
});

$('chat-project').addEventListener('change', refreshChats);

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

$('check').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const ok = await invoke('check_access', { path: $('c-path').value, write: false });
  note($('check-result'), ok ? 'Allowed — inside an approved folder.' : 'Denied — outside every approved folder.');
});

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

$('compact').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const json = await invoke('compact_chat', { chatId: $('cp-chat').value, summary: $('cp-summary').value });
  note($('compact-result'), json);
});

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

refreshProjects();
refreshGrants();
refreshWorkers();
