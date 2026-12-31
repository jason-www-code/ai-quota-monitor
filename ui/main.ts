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

await listen<PanelView>('panel-changed', (e) => renderPanel(e.payload));
renderPanel(await invoke<PanelView>('get_panel'));
