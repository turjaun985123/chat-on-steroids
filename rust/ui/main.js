// Chat On Steroids (Rust + Tauri) — Wave 0/1 shell UI.
// Talks to the Rust shell only through Tauri commands; all state and
// all permission decisions live in cos-core on the Rust side.
const invoke = window.__TAURI__ ? window.__TAURI__.core.invoke : null;

async function refreshProjects() {
  const list = document.getElementById('projects');
  list.innerHTML = '';
  if (!invoke) {
    list.innerHTML = '<li>(open inside the Tauri app to manage projects)</li>';
    return;
  }
  const projects = await invoke('list_projects');
  for (const p of projects) {
    const li = document.createElement('li');
    li.textContent = `${p.name} — ${p.root}`;
    list.appendChild(li);
  }
  if (projects.length === 0) list.innerHTML = '<li>No projects yet.</li>';
}

document.getElementById('add-project').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const name = document.getElementById('p-name').value;
  const root = document.getElementById('p-root').value;
  await invoke('add_project', {
    project: { id: `p-${Date.now()}`, name, root, context_folders: [] },
  });
  await refreshProjects();
});

document.getElementById('grant').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const n = await invoke('grant_folder', {
    root: document.getElementById('g-root').value,
    canWrite: document.getElementById('g-write').checked,
    canExecute: document.getElementById('g-exec').checked,
  });
  document.getElementById('grant-status').textContent = `${n} folder(s) approved.`;
});

document.getElementById('check').addEventListener('submit', async (e) => {
  e.preventDefault();
  if (!invoke) return;
  const ok = await invoke('check_access', {
    path: document.getElementById('c-path').value,
    write: false,
  });
  document.getElementById('check-result').textContent = ok
    ? 'Allowed — inside an approved folder.'
    : 'Denied — outside every approved folder.';
});

refreshProjects();
