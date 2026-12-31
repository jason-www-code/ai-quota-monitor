import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';

// 對應 crates/core/src/view.rs 的 LimitView 與 PanelView。
interface LimitView {
  name: string;
  rule: string;
  num: string;
  used_pct: number | null;
  time_pct: number | null;
  reset: string;
  note: string;
  tone: 'blue' | 'orange' | 'grey' | 'empty';
}
interface PanelView {
  five_hour: LimitView;
  seven_day: LimitView;
  footer: string;
}

const byId = <T extends HTMLElement>(id: string) => document.getElementById(id) as T;

for (const id of ['five_hour', 'seven_day']) {
  byId(id).append(byId<HTMLTemplateElement>('limit').content.cloneNode(true));
}

function renderLimit(section: HTMLElement, v: LimitView) {
  const part = (name: string) => section.querySelector<HTMLElement>(`[data-${name}]`)!;
  section.dataset.tone = v.tone;
  for (const key of ['name', 'rule', 'num', 'reset', 'note'] as const) part(key).textContent = v[key];
  part('used').style.width = `${v.used_pct ?? 0}%`;
  part('time').style.left = `${v.time_pct ?? 0}%`;
  part('meter').ariaLabel =
    v.used_pct === null ? `${v.name}沒有可用的數字` : `${v.name}已用 ${v.used_pct}%，時間過了 ${v.time_pct}%`;
}

function renderPanel(v: PanelView) {
  renderLimit(byId('five_hour'), v.five_hour);
  renderLimit(byId('seven_day'), v.seven_day);
  byId('footer').textContent = v.footer;
}

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') void invoke('hide_popover');
});
document.addEventListener('contextmenu', (e) => e.preventDefault());

interface Setup {
  connected: boolean;
  windows: boolean;
  distros: string[];
}
interface Settings {
  autostart: boolean;
  running_out: boolean;
  restored: boolean;
  connected: boolean;
  notifications_blocked: boolean;
}

type View = 'usage' | 'setup' | 'settings';

function show(view: View) {
  for (const id of ['usage', 'setup', 'settings']) byId(id).hidden = id !== view;
}

const input = (id: string) => byId<HTMLInputElement>(id);
const wsl = document.querySelector<HTMLInputElement>('input[name="place"][value="wsl"]')!;
const host = document.querySelector<HTMLInputElement>('input[name="place"][value="host"]')!;
const distro = byId<HTMLSelectElement>('distro');

function showDistro() {
  distro.hidden = !wsl.checked || distro.options.length < 2;
}

async function openSetup(message = '') {
  const setup = await invoke<Setup>('get_setup');
  byId('place').hidden = !setup.windows;
  distro.replaceChildren(...setup.distros.map((name) => new Option(name, name)));
  wsl.disabled = setup.distros.length === 0;
  (wsl.disabled ? host : wsl).checked = true;
  showDistro();
  byId('setup_message').textContent = message;
  show('setup');
}

byId('place').addEventListener('change', showDistro);

byId('connect_form').addEventListener('submit', async (e) => {
  e.preventDefault();
  const button = byId<HTMLButtonElement>('connect');
  const place = wsl.checked ? { kind: 'wsl', distro: distro.value } : { kind: 'host' };
  button.disabled = true;
  button.textContent = '連接中…';
  byId('setup_message').textContent = '';
  try {
    await invoke('connect', { place });
    renderPanel(await invoke<PanelView>('get_panel'));
    show('usage');
  } catch (error) {
    byId('setup_message').textContent = String(error);
  } finally {
    button.disabled = false;
    button.textContent = '連接';
  }
});

async function openSettings(message = '') {
  const s = await invoke<Settings>('get_settings');
  input('autostart').checked = s.autostart;
  input('running_out').checked = s.running_out;
  input('restored').checked = s.restored;
  input('claude').checked = s.connected;
  byId('blocked').hidden = !s.notifications_blocked;
  byId('settings_message').textContent = message;
  show('settings');
}

byId('open_settings').addEventListener('click', () => void openSettings());
byId('close_settings').addEventListener('click', () => show('usage'));

/** 執行設定變更；失敗時把畫面恢復成實際的設定，並說明原因。 */
async function change(action: () => Promise<unknown>) {
  try {
    await action();
  } catch (error) {
    await openSettings(String(error));
  }
}

input('autostart').addEventListener('change', (e) =>
  change(() => invoke('set_autostart', { value: (e.target as HTMLInputElement).checked })));
for (const name of ['running_out', 'restored']) {
  input(name).addEventListener('change', () => change(() => invoke('set_pref', { name, value: input(name).checked })));
}

input('claude').addEventListener('change', () =>
  change(async () => {
    input('claude').disabled = true;
    try {
      const result = await invoke<'restored' | 'changed_by_others'>('disconnect');
      await openSetup(
        result === 'restored'
          ? '已取消連接，Claude Code 的設定已恢復原狀。'
          : '已取消連接。你的 status line 在連接後有改過，所以沒有更動它。',
      );
    } finally {
      input('claude').disabled = false;
    }
  }));

await listen<PanelView>('panel-changed', (e) => renderPanel(e.payload));
renderPanel(await invoke<PanelView>('get_panel'));
if ((await invoke<Setup>('get_setup')).connected) show('usage');
else await openSetup();
