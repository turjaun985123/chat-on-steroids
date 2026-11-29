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

refreshProjects();
refreshGrants();
