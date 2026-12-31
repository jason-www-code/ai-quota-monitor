import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// 對應 crates/core 的 view.rs 與 tool.rs。
type Tool = 'claude' | 'codex' | 'agy';
interface LimitView {
  name: string;
  rule: string;
  num: string;
  left_pct: number | null;
  time_left_pct: number | null;
  reset: string;
  brief: string;
  note: string;
  tone: 'green' | 'orange' | 'red' | 'grey' | 'empty';
  warn: boolean;
}
interface ToolView {
  tool: Tool;
  title: string;
  plan: string | null;
  limits: LimitView[];
  groups: { name: string; limits: LimitView[] }[];
}
interface PanelView {
  tools: ToolView[];
  footer: string;
}
interface Setup {
  connected: Tool[];
  windows: boolean;
}
interface Settings {
  autostart: boolean;
  running_out: boolean;
  restored: boolean;
  connected: Tool[];
  notifications_blocked: boolean;
}

const TOOLS: { id: Tool; title: string; cli: string }[] = [
  { id: 'claude', title: 'Claude', cli: 'Claude Code' },
  { id: 'codex', title: 'Codex', cli: 'Codex CLI' },
  { id: 'agy', title: 'Gemini（AGY）', cli: 'Antigravity CLI' },
];

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;
const input = (id: string) => byId<HTMLInputElement>(id);
const button = (id: string) => byId<HTMLButtonElement>(id);

/** 複製範本，並取得裡面標了 `data-名稱` 的元素。 */
function stamp(template: string) {
  const root = byId<HTMLTemplateElement>(template).content.firstElementChild!.cloneNode(true) as HTMLElement;
  const part = (name: string) => root.querySelector<HTMLElement>(`[data-${name}]`)!;
  return { root, part };
}

// ---- 切換畫面與視窗大小 ----

type View = 'usage' | 'setup' | 'settings';
let current: View = 'usage';
let lastFit = '';

/** 把內容實際需要的高度告訴程式，由它決定視窗大小。 */
function fit() {
  if (byId(current).hidden) return; // 剛開啟，還沒決定要顯示哪個畫面
  let height = 2; // 上下框線
  for (const el of byId(current).children) {
    const box = el.matches('.scroll') ? el.firstElementChild! : el;
    height += box.getBoundingClientRect().height;
  }
  const request = { height: Math.ceil(height), pinned: current === 'setup' };
  const key = JSON.stringify(request);
  if (key === lastFit) return;
  lastFit = key;
  void invoke('fit', request);
}

function show(view: View) {
  current = view;
  for (const id of ['usage', 'setup', 'settings']) byId(id).hidden = id !== view;
  fit();
}

const observer = new ResizeObserver(fit);
for (const el of document.querySelectorAll('.content, footer')) observer.observe(el);

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') void invoke('hide_popover');
});
document.addEventListener('contextmenu', (e) => e.preventDefault());

// ---- 用量 ----

function renderLimit(template: string, v: LimitView, owner: string) {
  const { root, part } = stamp(template);
  root.dataset.tone = v.tone;
  root.classList.toggle('warn', v.warn);
  for (const key of ['name', 'rule', 'num', 'reset', 'brief', 'note'] as const) {
    const el = part(key);
    if (el) el.textContent = v[key];
  }
  part('left').style.width = `${v.left_pct ?? 0}%`;
  const time = v.time_left_pct === null ? '' : `，時間剩 ${v.time_left_pct}%`;
  part('meter').ariaLabel = `${owner} ${v.name}${v.left_pct === null ? '沒有可用的數字' : `剩 ${v.left_pct}%${time}`}`;
  return root;
}

function renderTool(t: ToolView) {
  const { root, part } = stamp('tool_view');
  part('title').textContent = t.title;
  part('plan').textContent = t.plan ?? '';
  root.append(...t.limits.map((l) => renderLimit('limit_view', l, t.title)));
  for (const g of t.groups) {
    const group = stamp('group_view');
    group.part('title').textContent = g.name;
    group.root.append(...g.limits.map((l) => renderLimit('row_view', l, `${t.title} ${g.name}`)));
    root.append(group.root);
  }
  return root;
}

function renderPanel(v: PanelView) {
  byId('tools').replaceChildren(...v.tools.map(renderTool));
  byId('empty').hidden = v.tools.length > 0;
  byId('footer').textContent = v.footer;
  fit();
}

async function openUsage() {
  renderPanel(await invoke<PanelView>('get_panel'));
  show('usage');
}

// ---- 連接 ----

const choices = new Map(
  TOOLS.map(({ id, title }) => {
    const { root, part } = stamp('tool_choice');
    part('title').textContent = title;
    byId('which').append(root);
    const box = root.querySelector('input')!;
    box.id = `connect_${id}`;
    return [id, { box, aside: part('aside'), message: part('message') }] as const;
  }),
);
const wsl = document.querySelector<HTMLInputElement>('input[name="place"][value="wsl"]')!;
const host = document.querySelector<HTMLInputElement>('input[name="place"][value="host"]')!;
const distro = byId<HTMLSelectElement>('distro');
const connected = new Set<Tool>();
let setupFrom: View | null = null;
/** 正在詢問有哪些 WSL。 */
let loading = false;
/** 第幾次打開連接畫面，用來略過太晚回來的結果。 */
let visit = 0;

type State = 'idle' | 'busy' | 'connected' | 'failed';

function mark(tool: Tool, state: State, message = '') {
  const { box, aside, message: line } = choices.get(tool)!;
  const cli = TOOLS.find((t) => t.id === tool)!.cli;
  aside.textContent = { idle: cli, busy: '連接中…', connected: '已連接', failed: '連接失敗' }[state];
  aside.dataset.state = state;
  line.textContent = message;
  if (state === 'connected') {
    connected.add(tool);
    box.checked = true;
  }
}

/** 還沒連接、而且有勾選的工具。 */
const wanted = () => TOOLS.map((t) => t.id).filter((id) => !connected.has(id) && choices.get(id)!.box.checked);

function refreshSetup(busy = false) {
  for (const [tool, { box }] of choices) box.disabled = busy || connected.has(tool);
  host.disabled = distro.disabled = busy || loading;
  wsl.disabled = busy || distro.options.length === 0;
  byId('distro_choice').hidden = !wsl.checked || distro.options.length < 2;
  button('connect').disabled = busy || loading || wanted().length === 0;
  button('close_setup').disabled = button('done').disabled = busy;
}

/** `select` 是要先勾好的工具，`from` 是按返回時回去的畫面，`message` 是要一起顯示的說明。 */
async function openSetup(select: Tool[], from: View | null = null, message = '') {
  const setup = await invoke<Setup>('get_setup');
  const mine = ++visit;
  setupFrom = from;
  connected.clear();
  for (const { id } of TOOLS) {
    choices.get(id)!.box.checked = select.includes(id);
    mark(id, setup.connected.includes(id) ? 'connected' : 'idle');
  }
  byId('setup_message').textContent = message;
  byId('setup_bar').hidden = from === null;
  byId('place').hidden = !setup.windows;
  distro.replaceChildren();
  wsl.checked = false;
  host.checked = !setup.windows;
  loading = setup.windows;
  button('connect').textContent = loading ? '準備中…' : '連接';
  button('connect').className = 'primary';
  button('done').hidden = true;
  refreshSetup();
  show('setup');
  if (!loading) return;

  // WSL 可能要等幾秒才回答，先把畫面顯示出來。
  const distros = await invoke<string[]>('get_distros');
  if (mine !== visit) return;
  distro.replaceChildren(...distros.map((name) => new Option(name, name)));
  (distros.length > 0 ? wsl : host).checked = true;
  loading = false;
  button('connect').textContent = '連接';
  refreshSetup();
}

byId('connect_form').addEventListener('change', () => refreshSetup());

byId('connect_form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const place = wsl.checked ? { kind: 'wsl', distro: distro.value } : { kind: 'host' };
  const tools = wanted();
  byId('setup_message').textContent = '';
  button('connect').textContent = '連接中…';
  refreshSetup(true);
  const results = await Promise.all(
    tools.map(async (tool) => {
      mark(tool, 'busy');
      try {
        await invoke('connect', { tool, place });
        mark(tool, 'connected');
        return true;
      } catch (error) {
        mark(tool, 'failed', String(error));
        return false;
      }
    }),
  );
  if (results.every(Boolean)) return openUsage();
  // 有失敗的就留在這裡，讓人看得到原因；要再試還是先用已連接的，由使用者決定。
  button('connect').textContent = '再試一次';
  button('connect').className = 'secondary';
  button('done').hidden = false;
  refreshSetup();
});

byId('done').addEventListener('click', () => void openUsage());
byId('open_setup').addEventListener('click', () => void openSetup(TOOLS.map((t) => t.id), 'usage'));
byId('close_setup').addEventListener('click', () => void (setupFrom === 'settings' ? openSettings() : openUsage()));

// ---- 設定 ----

const watched = new Map(
  TOOLS.map(({ id, title }) => {
    const { root, part } = stamp('tool_choice');
    part('title').textContent = title;
    byId('watched').append(root);
    const box = root.querySelector('input')!;
    box.id = `watch_${id}`;
    return [id, box] as const;
  }),
);

async function openSettings(message = '') {
  const s = await invoke<Settings>('get_settings');
  input('autostart').checked = s.autostart;
  input('running_out').checked = s.running_out;
  input('restored').checked = s.restored;
  for (const [tool, box] of watched) box.checked = s.connected.includes(tool);
  byId('blocked').hidden = !s.notifications_blocked;
  byId('settings_message').textContent = message;
  byId('forget').hidden = true;
  show('settings');
}

byId('open_settings').addEventListener('click', () => void openSettings());
byId('close_settings').addEventListener('click', () => void openUsage());

/** 執行設定變更；失敗時把畫面恢復成實際的設定，並說明原因。 */
async function change(action: () => Promise<unknown>) {
  try {
    await action();
  } catch (error) {
    await openSettings(String(error));
  }
}

input('autostart').addEventListener('change', () =>
  change(() => invoke('set_autostart', { value: input('autostart').checked })));
for (const name of ['running_out', 'restored']) {
  input(name).addEventListener('change', () => change(() => invoke('set_pref', { name, value: input(name).checked })));
}

const RESTORED = {
  restored: 'Claude Code 的設定已恢復原狀。',
  changed_by_others: '你的 status line 在連接後有改過，所以沒有更動它。',
  no_record:
    '已移除本程式的 status line，但找不到原本的記錄。如果你原本有設定，請從 ~/.claude/settings.json.backup- 開頭的備份找回。',
};

/** `force` 表示不管 Claude Code 的設定，只從本程式移除。 */
async function disconnect(tool: Tool, force = false) {
  const title = TOOLS.find((t) => t.id === tool)!.title;
  // 經由 WSL 要等幾秒，完成前不能離開，才看得到結果。
  const controls = [...watched.values(), button('close_settings'), button('forget')];
  for (const el of controls) el.disabled = true;
  byId('settings_message').textContent = `正在取消連接 ${title}…`;
  try {
    const result = await invoke<keyof typeof RESTORED>('disconnect', { tool, force });
    let message = `已取消連接 ${title}。`;
    if (tool === 'claude') message += force ? 'Claude Code 的設定沒有更動。' : RESTORED[result];
    const { connected: left } = await invoke<Setup>('get_setup');
    if (left.length > 0) await openSettings(message);
    // 全部取消了，直接回到連接畫面。不等它，因為它要等 WSL 回答才算完成。
    else void openSetup(TOOLS.map((t) => t.id), 'settings', message);
  } catch (error) {
    await openSettings(String(error));
    byId('forget').hidden = tool !== 'claude';
  } finally {
    for (const el of controls) el.disabled = false;
  }
}

for (const [tool, box] of watched) {
  box.addEventListener('change', () =>
    change(async () => {
      if (box.checked) return openSetup([tool], 'settings');
      await disconnect(tool);
    }));
}
byId('forget').addEventListener('click', () => void disconnect('claude', true));

await listen<PanelView>('panel-changed', (e) => renderPanel(e.payload));
const first = await invoke<PanelView>('get_panel');
renderPanel(first);
if (first.tools.length > 0) show('usage');
else await openSetup(TOOLS.map((t) => t.id));
