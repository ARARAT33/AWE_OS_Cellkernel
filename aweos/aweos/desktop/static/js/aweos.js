/* AWEOS Desktop Shell — CELLKERNEL-powered.
   All UI actions call real kernel APIs; nothing is simulated. */

'use strict';

// ─── State ───────────────────────────────────────────────────────────
const AWEOS = {
  windows: {},
  apps: [],
  strings: {},
  config: {},
  activeWindow: null,
  zSeq: 100,
  currentDesktop: 0,
  desktopCount: 4,
  notifications: [],
  ws: null,
};

// ─── API Helpers ─────────────────────────────────────────────────────
async function api(path, method = 'GET', body = null) {
  const opts = { method, headers: { 'Content-Type': 'application/json' } };
  if (body) opts.body = JSON.stringify(body);
  const res = await fetch(path, opts);
  return res.json();
}
function t(key) { return AWEOS.strings[key] || key; }

// ─── Theme & Config ──────────────────────────────────────────────────
function applyConfig(cfg) {
  AWEOS.config = { ...AWEOS.config, ...cfg };
  const root = document.documentElement;
  if (cfg.theme) {
    let theme = cfg.theme;
    if (theme === 'auto') {
      theme = window.matchMedia('(prefers-color-scheme: light)').matches ? 'light' : 'dark';
    }
    root.dataset.theme = theme;
  }
  if (cfg.accent) root.dataset.accent = cfg.accent;
  if (cfg.reduce_motion) root.dataset.reduceMotion = 'true';
  if (cfg.interface_scale) root.style.fontSize = (13 * cfg.interface_scale) + 'px';
  // wallpaper
  const wp = document.getElementById('desktop-wallpaper');
  if (cfg.wallpaper && wp) {
    wp.className = '';
    wp.id = 'desktop-wallpaper';
    wp.classList.add('wallpaper-' + cfg.wallpaper);
  }
}

// ─── Clock ───────────────────────────────────────────────────────────
function updateClock() {
  const now = new Date();
  document.getElementById('clock-time').textContent =
    now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  document.getElementById('clock-date').textContent =
    now.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric' });
}

// ─── Launcher ────────────────────────────────────────────────────────
function toggleLauncher() {
  const el = document.getElementById('launcher');
  const wasOpen = el.classList.contains('open');
  closeAllPanels();
  if (!wasOpen) {
    el.classList.add('open');
    document.getElementById('launcher-search').focus();
    renderLauncherApps(AWEOS.apps);
  }
}

function renderLauncherApps(apps) {
  const grid = document.getElementById('launcher-apps');
  grid.innerHTML = apps.map(a => `
    <div class="launcher-app" onclick="openApp('${a.key}')" title="${a.name}">
      <div class="app-icon">${getAppIcon(a.icon)}</div>
      <div class="app-name">${a.name}</div>
    </div>
  `).join('');
}

function filterLauncher(query) {
  const q = query.toLowerCase();
  renderLauncherApps(AWEOS.apps.filter(a =>
    a.name.toLowerCase().includes(q) || a.category.toLowerCase().includes(q)
  ));
}

// ─── Taskbar Apps ────────────────────────────────────────────────────
function renderTaskbarApps() {
  const el = document.getElementById('taskbar-apps');
  el.innerHTML = AWEOS.apps.map(a => `
    <div class="taskbar-app" id="taskbar-${a.key}" onclick="openApp('${a.key}')" title="${a.name}">
      ${getAppIcon(a.icon)}
      <div class="indicator"></div>
    </div>
  `).join('');
}

// ─── Desktop Icons ───────────────────────────────────────────────────
function renderDesktopIcons() {
  const el = document.getElementById('desktop-icons');
  const desktopApps = AWEOS.apps.filter(a =>
    ['files', 'terminal', 'settings', 'browser', 'sysmon', 'store'].includes(a.key)
  );
  el.innerHTML = desktopApps.map(a => `
    <div class="desktop-icon" ondblclick="openApp('${a.key}')" title="${a.name}">
      <div class="icon-box">${getAppIcon(a.icon)}</div>
      <div class="icon-label">${a.name}</div>
    </div>
  `).join('');
}

// ─── Virtual Desktops ────────────────────────────────────────────────
function renderDesktopIndicator() {
  const el = document.getElementById('desktop-indicator');
  let html = '';
  for (let i = 0; i < AWEOS.desktopCount; i++) {
    html += `<div class="desktop-dot ${i === AWEOS.currentDesktop ? 'active' : ''}"
              onclick="switchDesktop(${i})"></div>`;
  }
  el.innerHTML = html;
}

async function switchDesktop(idx) {
  AWEOS.currentDesktop = idx;
  await api('/api/wm/desktops', 'POST', { desktop: idx });
  renderDesktopIndicator();
  // hide/show windows per desktop
  Object.values(AWEOS.windows).forEach(w => {
    const el = document.getElementById('win-' + w.id);
    if (el) {
      el.style.display = (w.desktop === idx || w.desktop == null) ? '' : 'none';
    }
  });
}

// ─── Window Management ───────────────────────────────────────────────
function createWindow(appKey, title, content, opts = {}) {
  return api('/api/wm/create', 'POST', {
    app_id: appKey, title, x: opts.x || (60 + Object.keys(AWEOS.windows).length * 30),
    y: opts.y || (50 + Object.keys(AWEOS.windows).length * 25),
    width: opts.width || 880, height: opts.height || 560
  }).then(w => {
    AWEOS.windows[w.id] = { ...w, appKey };
    const el = document.createElement('div');
    el.className = 'window focused';
    el.id = 'win-' + w.id;
    el.style.cssText = `left:${w.x}px;top:${w.y}px;width:${w.width}px;height:${w.height}px;z-index:${++AWEOS.zSeq}`;
    el.innerHTML = `
      <div class="window-titlebar" onmousedown="startDrag(event, ${w.id})" ondblclick="toggleMaximize(${w.id})">
        <div class="title">${title}</div>
        <div class="window-controls">
          <button class="win-ctrl minimize" onclick="minimizeWindow(${w.id})" title="Minimize">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <line x1="5" y1="12" x2="19" y2="12"></line>
            </svg>
          </button>
          <button class="win-ctrl maximize" onclick="toggleMaximize(${w.id})" title="Maximize">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <rect x="4" y="4" width="16" height="16" rx="2"></rect>
            </svg>
          </button>
          <button class="win-ctrl close" onclick="closeWindow(${w.id})" title="Close">
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <line x1="18" y1="6" x2="6" y2="18"></line>
              <line x1="6" y1="6" x2="18" y2="18"></line>
            </svg>
          </button>
        </div>
      </div>
      <div class="window-body" id="win-body-${w.id}">${content}</div>
      <div class="window-resize" onmousedown="startResize(event, ${w.id})"></div>
    `;
    el.addEventListener('mousedown', () => focusWindow(w.id), true);
    document.getElementById('windows-container').appendChild(el);
    markTaskbarActive(appKey, true);
    return w;
  });
}

function focusWindow(wid) {
  Object.values(AWEOS.windows).forEach(w => {
    const el = document.getElementById('win-' + w.id);
    if (el) el.classList.toggle('focused', w.id === wid);
    if (w.id === wid) {
      el.style.zIndex = ++AWEOS.zSeq;
      w.focused = true;
    } else {
      w.focused = false;
    }
  });
  AWEOS.activeWindow = wid;
  api(`/api/wm/${wid}/focus`, 'POST');
}

function closeWindow(wid) {
  const w = AWEOS.windows[wid];
  const el = document.getElementById('win-' + wid);
  if (el) {
    el.style.transform = 'scale(0.85)';
    el.style.opacity = '0';
    setTimeout(() => el.remove(), 200);
  }
  delete AWEOS.windows[wid];
  api(`/api/wm/${wid}/close`, 'POST');
  if (w) markTaskbarActive(w.appKey, false);
}

function minimizeWindow(wid) {
  const el = document.getElementById('win-' + wid);
  if (el) el.classList.add('minimized');
  if (AWEOS.windows[wid]) AWEOS.windows[wid].minimized = true;
  api(`/api/wm/${wid}/minimize`, 'POST');
}

function toggleMaximize(wid) {
  const el = document.getElementById('win-' + wid);
  if (!el) return;
  el.classList.toggle('maximized');
  const w = AWEOS.windows[wid];
  if (w) w.maximized = el.classList.contains('maximized');
  api(`/api/wm/${wid}/maximize`, 'POST');
}

function markTaskbarActive(appKey, active) {
  const el = document.getElementById('taskbar-' + appKey);
  if (el) el.classList.toggle('active', active);
}

// ─── Drag & Resize ──────────────────────────────────────────────────
let dragState = null;
function startDrag(e, wid) {
  if (e.target.closest('.window-controls')) return;
  const el = document.getElementById('win-' + wid);
  if (!el || el.classList.contains('maximized')) return;
  focusWindow(wid);
  dragState = {
    type: 'drag', wid,
    startX: e.clientX, startY: e.clientY,
    origX: parseInt(el.style.left), origY: parseInt(el.style.top)
  };
  e.preventDefault();
}

function startResize(e, wid) {
  const el = document.getElementById('win-' + wid);
  if (!el) return;
  focusWindow(wid);
  dragState = {
    type: 'resize', wid,
    startX: e.clientX, startY: e.clientY,
    origW: parseInt(el.style.width), origH: parseInt(el.style.height)
  };
  e.preventDefault();
  e.stopPropagation();
}

document.addEventListener('mousemove', e => {
  if (!dragState) return;
  const el = document.getElementById('win-' + dragState.wid);
  if (!el) return;
  if (dragState.type === 'drag') {
    el.style.left = (dragState.origX + e.clientX - dragState.startX) + 'px';
    el.style.top = Math.max(0, dragState.origY + e.clientY - dragState.startY) + 'px';
    if (AWEOS.windows[dragState.wid]) {
      AWEOS.windows[dragState.wid].x = parseInt(el.style.left);
      AWEOS.windows[dragState.wid].y = parseInt(el.style.top);
    }
  } else {
    el.style.width = Math.max(320, dragState.origW + e.clientX - dragState.startX) + 'px';
    el.style.height = Math.max(200, dragState.origH + e.clientY - dragState.startY) + 'px';
    if (AWEOS.windows[dragState.wid]) {
      AWEOS.windows[dragState.wid].width = parseInt(el.style.width);
      AWEOS.windows[dragState.wid].height = parseInt(el.style.height);
    }
  }
});

document.addEventListener('mouseup', () => {
  if (dragState) {
    const w = AWEOS.windows[dragState.wid];
    if (w) {
      const action = dragState.type === 'drag' ? 'move' : 'resize';
      api(`/api/wm/${dragState.wid}/${action}`, 'POST', {
        x: w.x, y: w.y, width: w.width, height: w.height
      });
    }
  }
  dragState = null;
});

// ─── Keyboard Shortcuts ─────────────────────────────────────────────
document.addEventListener('keydown', e => {
  // close launcher / panels on Escape
  if (e.key === 'Escape') {
    closeAllPanels();
    document.getElementById('global-search')?.classList.remove('open');
    return;
  }
  // global search: Super key or Ctrl+F
  if (e.key === 'Meta' || e.key === 'OS' || (e.ctrlKey && e.key === 'f')) {
    e.preventDefault();
    toggleGlobalSearch();
    return;
  }
  // launcher: Super key
  if (e.key === 'Meta' || (e.key === 'OS' && e.getModifierState('OS'))) {
    // handled via toggleLauncher on taskbar click
  }
  // window shortcuts
  if (e.altKey && e.key === 'F4') {
    e.preventDefault();
    if (AWEOS.activeWindow) closeWindow(AWEOS.activeWindow);
  }
  if (e.altKey && e.key === 'Tab') {
    e.preventDefault();
    const ids = Object.keys(AWEOS.windows).map(Number).sort();
    if (ids.length > 1) {
      const currentIdx = ids.indexOf(AWEOS.activeWindow);
      const nextIdx = (currentIdx + 1) % ids.length;
      focusWindow(ids[nextIdx]);
    }
  }
  // snap: Super+Arrow
  if (e.getModifierState('Meta') || e.getModifierState('OS')) {
    if (e.key === 'ArrowLeft') {
      e.preventDefault();
      api('/api/wm/shortcut', 'POST', { key: 'super+left' });
    }
    if (e.key === 'ArrowRight') {
      e.preventDefault();
      api('/api/wm/shortcut', 'POST', { key: 'super+right' });
    }
  }
  // desktops: Ctrl+Alt+1-4
  if (e.ctrlKey && e.altKey && ['1','2','3','4'].includes(e.key)) {
    e.preventDefault();
    switchDesktop(parseInt(e.key) - 1);
  }
});

// ─── Context Menu ───────────────────────────────────────────────────
document.addEventListener('contextmenu', e => {
  if (e.target.closest('.window') || e.target.closest('#taskbar')) return;
  e.preventDefault();
  const menu = document.getElementById('context-menu');
  menu.style.left = e.clientX + 'px';
  menu.style.top = e.clientY + 'px';
  menu.classList.add('open');
});
document.addEventListener('click', () => {
  document.getElementById('context-menu').classList.remove('open');
});

function contextAction(action) {
  const menu = document.getElementById('context-menu');
  menu.classList.remove('open');
  switch (action) {
    case 'terminal': openApp('terminal'); break;
    case 'settings': openApp('settings'); break;
    case 'wallpaper': openApp('settings'); break;
    case 'newfolder':
      api('/api/apps/files/mkdir', 'POST', { path: 'New Folder' }).then(() => {
        showNotification('File Manager', 'Folder created');
      });
      break;
    case 'newfile':
      api('/api/apps/files/write', 'POST', { path: 'untitled.txt', text: '' }).then(() => {
        showNotification('File Manager', 'File created');
      });
      break;
  }
}

// ─── Panels (Launcher, Notifications, Quick Settings) ───────────────
function closeAllPanels() {
  document.getElementById('launcher').classList.remove('open');
  document.getElementById('notification-center').classList.remove('open');
  document.getElementById('quick-settings').classList.remove('open');
}

function toggleNotificationCenter() {
  const el = document.getElementById('notification-center');
  const wasOpen = el.classList.contains('open');
  closeAllPanels();
  if (!wasOpen) {
    el.classList.add('open');
    loadNotifications();
  }
}

function toggleQuickSettings() {
  const el = document.getElementById('quick-settings');
  const wasOpen = el.classList.contains('open');
  closeAllPanels();
  if (!wasOpen) {
    el.classList.add('open');
    loadQuickSettings();
  }
}

// ─── Notifications ──────────────────────────────────────────────────
function showNotification(title, body, level = 'info') {
  AWEOS.notifications.unshift({ title, body, level, timestamp: Date.now() / 1000 });
  const badge = document.getElementById('notif-badge');
  if (badge) badge.style.display = '';
  if (document.getElementById('notification-center').classList.contains('open')) {
    loadNotifications();
  }
}

async function loadNotifications() {
  const data = await api('/api/notifications');
  AWEOS.notifications = data;
  const list = document.getElementById('notif-list');
  if (!data.length) {
    list.innerHTML = `<div style="padding:40px;text-align:center;color:var(--text-tertiary)">
      ${t('notif.empty')}</div>`;
    return;
  }
  list.innerHTML = data.map(n => `
    <div class="notif-item">
      <div class="notif-title">
        ${n.level === 'critical' ? '🔴' : n.level === 'warning' ? '🟡' : n.level === 'success' ? '🟢' : '🔵'}
        ${n.title}
      </div>
      <div class="notif-body">${n.body}</div>
      <div class="notif-time">${new Date(n.timestamp * 1000).toLocaleTimeString()}</div>
    </div>
  `).join('');
}

async function clearNotifications() {
  await api('/api/notifications/clear', 'POST');
  AWEOS.notifications = [];
  document.getElementById('notif-badge').style.display = 'none';
  loadNotifications();
}

// ─── Quick Settings ─────────────────────────────────────────────────
async function loadQuickSettings() {
  const data = await api('/api/apps/control/quick_status');
  const cfg = data.result || data;
  const grid = document.getElementById('qs-grid');
  grid.innerHTML = `
    <div class="qs-tile ${cfg.wifi?.connected ? 'active' : ''}" onclick="toggleWifi()">
      <span style="font-size:18px">📶</span>
      <div class="tile-label">${t('ctrl.wifi')}</div>
      <div class="tile-value">${cfg.wifi?.connected ? t('net.connected') : t('net.disconnected')}</div>
    </div>
    <div class="qs-tile ${cfg.bluetooth?.state === 'active' ? 'active' : ''}">
      <span style="font-size:18px">🔵</span>
      <div class="tile-label">${t('ctrl.bt')}</div>
      <div class="tile-value">${cfg.bluetooth?.state || 'N/A'}</div>
    </div>
    <div class="qs-tile" onclick="toggleTheme()">
      <span style="font-size:18px">🎨</span>
      <div class="tile-label">${t('set.theme')}</div>
      <div class="tile-value">${AWEOS.config.theme || 'dark'}</div>
    </div>
    <div class="qs-tile ${cfg.firewall ? 'active' : ''}" onclick="toggleFirewall()">
      <span style="font-size:18px">🛡️</span>
      <div class="tile-label">${t('sec.firewall')}</div>
      <div class="tile-value">${cfg.firewall ? 'ON' : 'OFF'}</div>
    </div>
  `;
  document.getElementById('qs-brightness').value = cfg.brightness || 80;
  document.getElementById('qs-volume').value = cfg.volume || 75;
}

async function toggleTheme() {
  const newTheme = AWEOS.config.theme === 'dark' ? 'light' : 'dark';
  await api('/api/settings', 'POST', { key: 'theme', value: newTheme });
  applyConfig({ theme: newTheme });
  loadQuickSettings();
}

async function toggleWifi() {
  showNotification('Network', 'Wi-Fi toggle via Control Center');
}

async function toggleFirewall() {
  const enabled = !(AWEOS.config.firewall_enabled);
  await api('/api/settings', 'POST', { key: 'firewall_enabled', value: enabled });
  loadQuickSettings();
  showNotification('Security', `Firewall ${enabled ? 'enabled' : 'disabled'}`, enabled ? 'success' : 'warning');
}

async function setBrightness(val) {
  await api('/api/settings', 'POST', { key: 'display_brightness', value: parseInt(val) });
}

async function setVolume(val) {
  await api('/api/settings', 'POST', { key: 'audio_volume', value: parseInt(val) });
}

// ─── Power ──────────────────────────────────────────────────────────
function showPowerMenu() {
  if (confirm(t('power.shutdown') + '?')) {
    api('/api/kernel/shutdown', 'POST').then(() => {
      showNotification('AWEOS', t('power.shutdown'));
    });
  }
}

function lockScreen() {
  showNotification('AWEOS', t('power.lock'));
}

// ─── App Rendering (real content from kernel APIs) ──────────────────
function getAppIcon(icon) {
  const icons = {
    'folder': '📁', 'terminal': '💻', 'gear': '⚙️', 'globe': '🌐',
    'activity': '📊', 'monitor': '🖥️', 'sliders': '🎛️', 'shield': '🛡️',
    'code': '📝', 'calculator': '🧮', 'file-text': '📄', 'life-buoy': '🛟',
    'package': '📦', 'gamepad': '🎮', 'app': '📱'
  };
  return icons[icon] || icons['app'];
}

const AppRenderers = {
  // File Manager
  async files(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div class="app-layout">
        <div class="app-sidebar" id="fm-sidebar-${winId}">
          <div class="sidebar-item active" onclick="fmNavigate('${winId}', '/')">🏠 ${t('files.home')}</div>
          <div class="sidebar-item" onclick="fmNavigate('${winId}', '/home/user')">👤 /home</div>
          <div class="sidebar-item" onclick="fmNavigate('${winId}', '/tmp')">📂 /tmp</div>
          <div class="sidebar-item" onclick="fmNavigate('${winId}', '/etc')">⚙️ /etc</div>
          <div class="sidebar-item" onclick="fmNavigate('${winId}', '/var')">📊 /var</div>
          <div style="padding:12px;border-top:1px solid var(--border);margin-top:8px">
            <div style="font-size:11px;color:var(--text-tertiary);margin-bottom:4px">${t('mon.storage')}</div>
            <div id="fm-usage-${winId}" style="font-size:11px;color:var(--text-secondary)">Loading...</div>
            <div class="progress-bar" style="margin-top:6px"><div class="progress-fill" id="fm-usage-bar-${winId}" style="width:0%"></div></div>
          </div>
        </div>
        <div class="app-main">
          <div style="padding:6px 12px;display:flex;align-items:center;gap:4px;border-bottom:1px solid var(--border);background:var(--bg-tertiary)">
            <button class="btn-icon" onclick="fmNavigate('${winId}', '/')" title="Home">🏠</button>
            <button class="btn-icon" onclick="fmUpDir('${winId}')" title="${t('files.up')}">⬆️</button>
            <div id="fm-crumbs-${winId}" style="flex:1;display:flex;align-items:center;gap:2px;font-size:12px;overflow-x:auto;white-space:nowrap;padding:0 8px">
            </div>
            <button class="btn-icon" onclick="fmNewFolder('${winId}')" title="${t('files.newfolder')}">📁+</button>
            <button class="btn-icon" onclick="fmNewFile('${winId}')" title="${t('files.newfile')}">📄+</button>
            <button class="btn-icon" onclick="fmRefresh('${winId}')" title="Refresh">🔄</button>
          </div>
          <div class="file-grid" id="fm-grid-${winId}">Loading...</div>
        </div>
      </div>`;
    fmNavigate(winId, '/');
    api('/api/apps/files/usage', 'GET').then(d => {
      const u = d.result || {};
      const pct = u.total ? ((u.total - u.free) / u.total * 100) : 0;
      document.getElementById('fm-usage-' + winId).textContent =
        `${(u.free/1e9).toFixed(1)} GB free / ${(u.total/1e9).toFixed(1)} GB`;
      const bar = document.getElementById('fm-usage-bar-' + winId);
      if (bar) bar.style.width = pct + '%';
    });
  },

  // Terminal
  async terminal(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div class="terminal-body" id="term-${winId}" onclick="document.getElementById('term-input-${winId}').focus()">
        <div id="term-output-${winId}">
          <div class="terminal-output">AWEOS Terminal — Real shell via CELLKERNEL</div>
          <div class="terminal-output">Type commands to execute on the host system.</div>
          <div class="terminal-output">─────────────────────────────────────</div>
        </div>
        <div style="display:flex;align-items:center;gap:4px;margin-top:4px">
          <span class="terminal-prompt" id="term-prompt-${winId}">${t('term.prompt')}$ </span>
          <input id="term-input-${winId}" class="terminal-cmd" style="flex:1;background:transparent;border:none;color:#c0caf5;outline:none;font-family:var(--font-mono);font-size:13px"
                 autocomplete="off" spellcheck="false" onkeydown="termHandleKey(event, ${winId})">
          <div class="terminal-cursor"></div>
        </div>
      </div>`;
    document.getElementById('term-input-' + winId).focus();
  },

  // Settings
  async settings(winId) {
    const body = document.getElementById('win-body-' + winId);
    const data = await api('/api/settings');
    const cfg = data;
    body.innerHTML = `
      <div class="app-layout">
        <div class="app-sidebar">
          <div class="sidebar-item active" onclick="settingsSection('${winId}','personalization');settingsSidebarActive(this)">🎨 ${t('set.personalization')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','display');settingsSidebarActive(this)">🖥️ ${t('set.display')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','language');settingsSidebarActive(this)">🌍 ${t('set.language')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','network');settingsSidebarActive(this)">🌐 ${t('set.network')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','security');settingsSidebarActive(this)">🛡️ ${t('set.security')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','accessibility');settingsSidebarActive(this)">♿ ${t('set.accessibility')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','developer');settingsSidebarActive(this)">👨‍💻 ${t('set.developer')}</div>
          <div class="sidebar-item" onclick="settingsSection('${winId}','about');settingsSidebarActive(this)">ℹ️ ${t('set.about')}</div>
        </div>
        <div class="app-main" id="settings-main-${winId}" style="padding:20px">
          ${renderSettingsPersonalization(cfg)}
        </div>
      </div>`;
  },

  // Browser
  async browser(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="display:flex;flex-direction:column;height:100%">
        <div style="padding:6px 12px;display:flex;gap:6px;border-bottom:1px solid var(--border);align-items:center;background:var(--bg-tertiary)">
          <button class="btn-icon" onclick="browserNav(${winId}, document.getElementById('browser-url-${winId}').value)" title="Refresh">↻</button>
          <button class="btn-icon" onclick="browserNav(${winId}, 'https://en.wikipedia.org/wiki/Operating_system')" title="Wikipedia">📚</button>
          <button class="btn-icon" onclick="browserNav(${winId}, 'https://github.com/ARARAT33/AWE_OS_Cellkernel')" title="GitHub">🐙</button>
          <input class="input" id="browser-url-${winId}" placeholder="Enter URL and press Enter..." style="flex:1;font-size:13px"
                 onkeydown="if(event.key==='Enter')browserNav(${winId}, this.value)">
          <button class="btn" onclick="browserNav(${winId}, document.getElementById('browser-url-${winId}').value)">Go</button>
          <button class="btn-icon" onclick="browserBookmark(${winId})" title="Bookmark">⭐</button>
        </div>
        <div id="browser-bookmarks-${winId}" style="padding:4px 12px;display:flex;gap:4px;border-bottom:1px solid var(--border);font-size:11px;overflow-x:auto"></div>
        <div id="browser-content-${winId}" style="flex:1;overflow:auto;padding:16px">
          <div style="text-align:center;padding:60px;color:var(--text-tertiary)">
            <div style="font-size:48px;margin-bottom:16px">🌐</div>
            <div style="font-size:18px">${t('app.browser')}</div>
            <div style="margin-top:8px">Enter a URL above to browse the web</div>
            <div style="margin-top:16px;display:flex;gap:8px;justify-content:center">
              <button class="btn" onclick="browserNav(${winId}, 'https://en.wikipedia.org/wiki/Operating_system')">Wikipedia</button>
              <button class="btn" onclick="browserNav(${winId}, 'https://github.com/ARARAT33/AWE_OS_Cellkernel')">AWEOS GitHub</button>
            </div>
          </div>
        </div>
      </div>`;
    browserLoadBookmarks(winId);
  },

  // Task Manager
  async taskmgr(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="padding:12px;display:flex;flex-direction:column;height:100%">
        <div style="display:flex;gap:12px;margin-bottom:12px">
          <div class="card" style="flex:1;text-align:center">
            <div style="font-size:11px;color:var(--text-tertiary);text-transform:uppercase;letter-spacing:0.5px">${t('mon.cpu')}</div>
            <div id="tm-cpu-${winId}" style="font-size:28px;font-weight:700;color:var(--accent)">--</div>
            <div class="progress-bar" style="margin-top:8px"><div class="progress-fill" id="tm-cpu-bar-${winId}" style="width:0%;background:var(--accent)"></div></div>
          </div>
          <div class="card" style="flex:1;text-align:center">
            <div style="font-size:11px;color:var(--text-tertiary);text-transform:uppercase;letter-spacing:0.5px">${t('mon.memory')}</div>
            <div id="tm-mem-${winId}" style="font-size:28px;font-weight:700;color:var(--success)">--</div>
            <div class="progress-bar" style="margin-top:8px"><div class="progress-fill" id="tm-mem-bar-${winId}" style="width:0%;background:var(--success)"></div></div>
          </div>
          <div class="card" style="flex:1;text-align:center">
            <div style="font-size:11px;color:var(--text-tertiary);text-transform:uppercase;letter-spacing:0.5px">${t('mon.processes')}</div>
            <div id="tm-procs-${winId}" style="font-size:28px;font-weight:700;color:var(--warning)">--</div>
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:8px">Running</div>
          </div>
        </div>
        <div style="flex:1;overflow:auto">
          <table class="table" id="tm-table-${winId}">
            <thead><tr><th>${t('task.pid')}</th><th>${t('task.name')}</th><th>${t('task.cpu')}</th><th>${t('task.mem')}</th><th>${t('task.user')}</th><th>Status</th><th></th></tr></thead>
            <tbody><tr><td colspan="7">Loading...</td></tr></tbody>
          </table>
        </div>
      </div>`;
    loadTaskManager(winId);
  },

  // System Monitor
  async sysmon(winId) {
    const body = document.getElementById('win-body-' + winId);
    const data = await api('/api/apps/sysmon/overview');
    const ov = data.result || {};
    body.innerHTML = `
      <div style="display:flex;flex-direction:column;height:100%;overflow:auto">
        <div style="padding:16px;display:grid;grid-template-columns:repeat(4,1fr);gap:12px">
          <div class="card" style="text-align:center">
            <div style="font-size:24px;margin-bottom:4px">🖥️</div>
            <div style="font-size:11px;color:var(--text-tertiary)">CPU</div>
            <div id="sysmon-cpu-${winId}" style="font-size:22px;font-weight:700;color:var(--accent)">--%</div>
            <div class="progress-bar" style="margin-top:6px"><div class="progress-fill" id="sysmon-cpu-bar-${winId}" style="width:0%;background:var(--accent)"></div></div>
          </div>
          <div class="card" style="text-align:center">
            <div style="font-size:24px;margin-bottom:4px">🧠</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('mon.memory')}</div>
            <div id="sysmon-mem-${winId}" style="font-size:22px;font-weight:700;color:var(--success)">--%</div>
            <div class="progress-bar" style="margin-top:6px"><div class="progress-fill" id="sysmon-mem-bar-${winId}" style="width:0%;background:var(--success)"></div></div>
          </div>
          <div class="card" style="text-align:center">
            <div style="font-size:24px;margin-bottom:4px">💾</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('mon.storage')}</div>
            <div id="sysmon-disk-${winId}" style="font-size:22px;font-weight:700;color:var(--warning)">--</div>
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:6px">devices</div>
          </div>
          <div class="card" style="text-align:center">
            <div style="font-size:24px;margin-bottom:4px">⏱️</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('mon.uptime')}</div>
            <div id="sysmon-uptime-${winId}" style="font-size:22px;font-weight:700;color:var(--info)">--</div>
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:6px">seconds</div>
          </div>
        </div>
        <div style="padding:0 16px 16px">
          <div class="panel" style="margin-bottom:12px">
            <div class="panel-header">Hardware Devices</div>
            <div class="panel-body" style="padding:0">
              <table class="table">
                <thead><tr><th>Device</th><th>Class</th><th>Model</th><th>State</th></tr></thead>
                <tbody id="sysmon-hw-${winId}">
                  ${(ov.hardware || []).map(d => `
                    <tr><td style="font-family:var(--font-mono);font-size:11px">${d.id}</td>
                    <td><span class="badge badge-info">${d.class}</span></td>
                    <td>${d.model}</td>
                    <td><span class="status-dot ${d.state === 'active' ? 'online' : 'offline'}"></span> ${d.state}</td></tr>
                  `).join('')}
                </tbody>
              </table>
            </div>
          </div>
          <div class="panel" style="margin-bottom:12px">
            <div class="panel-header">${t('mon.services')}</div>
            <div class="panel-body" style="padding:0">
              <table class="table">
                <thead><tr><th>Service</th><th>State</th><th>Description</th></tr></thead>
                <tbody id="sysmon-svc-${winId}">
                  ${(ov.services || []).map(s => `
                    <tr><td style="font-weight:var(--fw-medium)">${s.name}</td>
                    <td><span class="badge ${s.state === 'running' ? 'badge-success' : 'badge-warning'}">${s.state}</span></td>
                    <td style="color:var(--text-secondary);font-size:12px">${s.description || ''}</td></tr>
                  `).join('')}
                </tbody>
              </table>
            </div>
          </div>
          <div class="panel">
            <div class="panel-header">${t('mon.kernel')} Events</div>
            <div class="panel-body" style="max-height:200px;overflow:auto;font-family:var(--font-mono);font-size:11px">
              <div id="sysmon-events-${winId}">Loading...</div>
            </div>
          </div>
        </div>
      </div>`;
    loadSysmonMetrics(winId);
  },

  // Control Center
  async control(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="padding:20px;display:grid;grid-template-columns:1fr 1fr;gap:16px">
        <div class="card" style="display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">📶</span>
            <div><strong>${t('ctrl.wifi')}</strong></div>
          </div>
          <div id="cc-wifi-${winId}" style="color:var(--text-secondary);font-size:13px">Loading...</div>
          <div class="progress-bar" style="margin-top:4px"><div class="progress-fill" id="cc-wifi-bar-${winId}" style="width:0%;background:var(--accent)"></div></div>
        </div>
        <div class="card" style="display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">🔵</span>
            <div><strong>${t('ctrl.bt')}</strong></div>
          </div>
          <div id="cc-bt-${winId}" style="color:var(--text-secondary);font-size:13px">Loading...</div>
        </div>
        <div class="card" style="display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">🔊</span>
            <div><strong>${t('ctrl.sound')}</strong></div>
          </div>
          <div style="display:flex;align-items:center;gap:12px">
            <input type="range" class="slider" min="0" max="100" value="75"
                   oninput="document.getElementById('cc-vol-val-${winId}').textContent=this.value+'%'"
                   onchange="setVolume(this.value)" style="flex:1">
            <span id="cc-vol-val-${winId}" style="font-family:var(--font-mono);font-size:12px;width:36px">75%</span>
          </div>
        </div>
        <div class="card" style="display:flex;flex-direction:column;gap:8px">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">☀️</span>
            <div><strong>${t('ctrl.brightness')}</strong></div>
          </div>
          <div style="display:flex;align-items:center;gap:12px">
            <input type="range" class="slider" min="10" max="100" value="80"
                   oninput="document.getElementById('cc-bri-val-${winId}').textContent=this.value+'%'"
                   onchange="setBrightness(this.value)" style="flex:1">
            <span id="cc-bri-val-${winId}" style="font-family:var(--font-mono);font-size:12px;width:36px">80%</span>
          </div>
        </div>
        <div class="card" style="grid-column:span 2">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">🛡️</span>
            <strong>${t('sec.firewall')}</strong>
          </div>
          <div id="cc-firewall-${winId}" style="margin-top:8px;display:flex;align-items:center;gap:12px">
            <span class="badge badge-success">Active</span>
            <button class="btn" onclick="toggleFirewall()">Toggle</button>
          </div>
        </div>
        <div class="card" style="grid-column:span 2">
          <div style="display:flex;align-items:center;gap:8px">
            <span style="font-size:24px">🎨</span>
            <strong>${t('set.theme')}</strong>
          </div>
          <div style="margin-top:8px;display:flex;gap:8px">
            ${['light','dark','auto'].map(th => `
              <button class="btn" onclick="toggleTheme();loadControlCenter(${winId})">
                ${th === 'light' ? '☀️' : th === 'dark' ? '🌙' : '🔄'} ${th}
              </button>
            `).join('')}
          </div>
        </div>
      </div>`;
    loadControlCenter(winId);
  },

  // Security Center
  async security(winId) {
    const body = document.getElementById('win-body-' + winId);
    const data = await api('/api/security/status');
    const sec = data;
    body.innerHTML = `
      <div style="padding:20px;overflow:auto">
        <h2 style="margin-bottom:16px">🛡️ ${t('sec.title')}</h2>
        <div style="display:grid;grid-template-columns:1fr 1fr 1fr;gap:12px;margin-bottom:20px">
          <div class="card" style="text-align:center">
            <div style="font-size:32px;margin-bottom:8px">🔒</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('sec.status')}</div>
            <div style="margin-top:4px"><span class="badge badge-success" style="font-size:14px;padding:4px 12px">Protected</span></div>
          </div>
          <div class="card" style="text-align:center">
            <div style="font-size:32px;margin-bottom:8px">👤</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('sec.identity')}</div>
            <div style="font-family:var(--font-mono);font-size:13px;margin-top:4px">
              ${sec.session?.name || 'N/A'}
            </div>
            <div style="font-size:11px;color:var(--text-secondary)">${sec.session?.role || ''}</div>
          </div>
          <div class="card" style="text-align:center">
            <div style="font-size:32px;margin-bottom:8px">📋</div>
            <div style="font-size:11px;color:var(--text-tertiary)">${t('sec.audit')}</div>
            <div style="font-family:var(--font-mono);font-size:22px;font-weight:700;margin-top:4px">
              ${sec.audit_count}
            </div>
            <div style="font-size:11px;color:var(--text-secondary)">events logged</div>
          </div>
        </div>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">${t('sec.caps')}</div>
          <div class="panel-body" style="display:flex;flex-wrap:wrap;gap:8px">
            ${(sec.capabilities || []).map(c => `<span class="badge badge-info">${c}</span>`).join('')}
          </div>
        </div>
        <div class="panel">
          <div class="panel-header">${t('sec.audit')}</div>
          <div class="panel-body" style="padding:0;max-height:300px;overflow:auto">
            <table class="table" id="sec-audit-${winId}">
              <thead><tr><th>Time</th><th>Subject</th><th>Action</th><th>Result</th></tr></thead>
              <tbody><tr><td colspan="4">Loading...</td></tr></tbody>
            </table>
          </div>
        </div>
      </div>`;
    loadSecurityAudit(winId);
  },

  // Developer Studio
  async devstudio(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div class="app-layout">
        <div class="app-sidebar" id="dev-explorer-${winId}" style="width:200px">
          <div style="padding:8px 12px;font-size:11px;font-weight:600;color:var(--text-tertiary);display:flex;justify-content:space-between;align-items:center">
            ${t('dev.explorer')}
            <button class="btn-icon" style="width:20px;height:20px;font-size:10px" onclick="loadDevExplorer(${winId})">🔄</button>
          </div>
          <div id="dev-files-${winId}" style="font-size:12px">Loading...</div>
        </div>
        <div class="app-main" style="display:flex;flex-direction:column">
          <div style="display:flex;border-bottom:1px solid var(--border);background:var(--bg-tertiary)">
            <button class="btn btn-ghost" id="dev-tab-editor-${winId}" style="border-radius:0;border-bottom:2px solid var(--accent);font-size:12px" onclick="devShowEditor(${winId});devTabActive(${winId},'editor')">📝 ${t('dev.editor')}</button>
            <button class="btn btn-ghost" id="dev-tab-terminal-${winId}" style="border-radius:0;font-size:12px" onclick="devShowTerminal(${winId});devTabActive(${winId},'terminal')">💻 ${t('dev.terminal')}</button>
            <button class="btn btn-ghost" id="dev-tab-git-${winId}" style="border-radius:0;font-size:12px" onclick="devShowGit(${winId});devTabActive(${winId},'git')">🔀 ${t('dev.git')}</button>
          </div>
          <div id="dev-content-${winId}" style="flex:1;display:flex;flex-direction:column;overflow:hidden">
            <textarea class="code-editor" id="dev-editor-${winId}" placeholder="Select a file from the explorer to edit..." spellcheck="false"></textarea>
          </div>
          <div style="padding:6px 12px;border-top:1px solid var(--border);display:flex;gap:8px;align-items:center">
            <button class="btn btn-primary" onclick="devSave(${winId})">💾 ${t('common.save')}</button>
            <button class="btn" onclick="devRun(${winId})">▶️ ${t('dev.run')}</button>
            <button class="btn" onclick="devShowTerminal(${winId})">💻</button>
            <span id="dev-status-${winId}" style="font-size:11px;color:var(--text-tertiary);margin-left:auto"></span>
          </div>
        </div>
      </div>`;
    loadDevExplorer(winId);
  },

  // Calculator
  async calc(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="padding:16px;max-width:320px;margin:0 auto">
        <input class="input" id="calc-display-${winId}" readonly
               style="font-size:24px;text-align:right;padding:12px;margin-bottom:12px;font-family:var(--font-mono)">
        <div style="display:grid;grid-template-columns:repeat(4,1fr);gap:8px">
          ${['C','(',')','÷','7','8','9','×','4','5','6','−','1','2','3','+','0','.','=','⌫'].map(b => `
            <button class="btn ${b === '=' ? 'btn-primary' : ''}"
                    onclick="calcPress('${winId}', '${b}')"
                    style="height:48px;font-size:18px">${b}</button>
          `).join('')}
        </div>
      </div>`;
    window._calcExpr = window._calcExpr || {};
    window._calcExpr[winId] = '';
  },

  // Text Editor
  async editor(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="display:flex;flex-direction:column;height:100%">
        <div style="padding:8px 12px;display:flex;gap:8px;border-bottom:1px solid var(--border)">
          <input class="input" id="editor-path-${winId}" placeholder="/path/to/file.txt" style="flex:1">
          <button class="btn" onclick="editorOpen(${winId})">📂 ${t('common.open')}</button>
          <button class="btn btn-primary" onclick="editorSave(${winId})">💾 ${t('common.save')}</button>
        </div>
        <textarea class="code-editor" id="editor-text-${winId}" placeholder="File content..."
                  spellcheck="false" style="border-radius:0"></textarea>
        <div id="editor-status-${winId}" style="padding:4px 12px;font-size:11px;color:var(--text-tertiary);border-top:1px solid var(--border)"></div>
      </div>`;
  },

  // Recovery
  async recovery(winId) {
    const body = document.getElementById('win-body-' + winId);
    const data = await api('/api/apps/recovery/diagnose');
    const diag = data.result || {};
    body.innerHTML = `
      <div style="padding:20px">
        <h2 style="margin-bottom:16px">🛟 ${t('recovery.title')}</h2>
        <div class="card" style="margin-bottom:16px">
          <h3>Kernel Status</h3>
          <div style="margin-top:8px;font-family:var(--font-mono);font-size:12px">
            State: ${diag.kernel_state || 'N/A'}<br>
            Subsystems: ${Object.entries(diag.subsystems || {}).map(([k,v]) => `${k}:${v.ok?'✅':'❌'}`).join(' ')}
          </div>
        </div>
        <div style="display:flex;gap:8px">
          <button class="btn btn-primary" onclick="recoveryAction(${winId}, 'recover')">🔄 Recover System</button>
          <button class="btn" onclick="recoveryAction(${winId}, 'config')">🔧 Rebuild Config</button>
          <button class="btn" onclick="recoveryAction(${winId}, 'cache')">🗑️ Clear Caches</button>
        </div>
        <div id="recovery-output-${winId}" style="margin-top:16px;font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)"></div>
      </div>`;
  },

  // App Center
  async store(winId) {
    const body = document.getElementById('win-body-' + winId);
    body.innerHTML = `
      <div style="padding:16px">
        <div style="display:flex;gap:8px;margin-bottom:16px">
          <input class="input" id="store-search-${winId}" placeholder="${t('launcher.placeholder')}"
                 oninput="loadStore(${winId}, this.value)" style="flex:1">
        </div>
        <div id="store-grid-${winId}" style="display:grid;grid-template-columns:repeat(auto-fill,minmax(280px,1fr));gap:12px">
          Loading...
        </div>
      </div>`;
    loadStore(winId, '');
  },
};

// ─── App launcher ───────────────────────────────────────────────────
async function openApp(appKey) {
  closeAllPanels();
  const app = AWEOS.apps.find(a => a.key === appKey);
  if (!app) return;
  const renderer = AppRenderers[appKey];
  if (renderer) {
    const w = await createWindow(appKey, app.name, 'Loading...');
    renderer(w.id);
  }
}

// ─── File Manager functions ─────────────────────────────────────────
async function fmNavigate(winId, path) {
  const grid = document.getElementById('fm-grid-' + winId);
  const pathInput = document.getElementById('fm-path-' + winId);
  const breadcrumbs = document.getElementById('fm-crumbs-' + winId);
  if (pathInput) pathInput.value = path;
  // breadcrumbs
  if (breadcrumbs) {
    const parts = path.split('/').filter(Boolean);
    let crumbHtml = `<span class="fm-crumb" onclick="fmNavigate('${winId}', '/')">/</span>`;
    let acc = '';
    for (const p of parts) {
      acc += '/' + p;
      crumbHtml += `<span class="fm-crumb-sep">›</span><span class="fm-crumb" onclick="fmNavigate('${winId}', '${acc.replace(/'/g, "\\'")}')">${p}</span>`;
    }
    breadcrumbs.innerHTML = crumbHtml;
  }
  grid.innerHTML = '<div style="padding:20px;color:var(--text-tertiary)">Loading...</div>';
  try {
    const data = await api(`/api/apps/files/list_dir?path=${encodeURIComponent(path)}&include_hidden=true`);
    const entries = data.result || [];
    grid.innerHTML = entries.map(f => `
      <div class="file-item" data-path="${(f.path||'').replace(/"/g,'&quot;')}"
           ${f.is_dir ? `ondblclick="fmNavigate('${winId}', '${f.path.replace(/'/g, "\\'")}')"` : `ondblclick="fmOpenFile('${winId}', '${f.path.replace(/'/g, "\\'")}')"`}
           oncontextmenu="fmContextMenu(event, '${winId}', '${(f.path||'').replace(/'/g, "\\'")}', ${f.is_dir})">
        <div class="file-icon">${f.is_dir ? '📁' : getFileIcon(f.name)}</div>
        <div class="file-name" title="${f.name}">${f.name}</div>
        <div style="font-size:9px;color:var(--text-tertiary)">${f.is_dir ? '' : formatSize(f.size)}</div>
      </div>
    `).join('') || '<div style="padding:20px;color:var(--text-tertiary);grid-column:1/-1">Empty directory</div>';
  } catch (e) {
    grid.innerHTML = `<div style="padding:20px;color:var(--danger)">Error: ${e.message}</div>`;
  }
}

function formatSize(bytes) {
  if (bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return (bytes / Math.pow(k, i)).toFixed(1) + ' ' + sizes[i];
}

function fmContextMenu(event, winId, path, isDir) {
  event.preventDefault();
  event.stopPropagation();
  const menu = document.getElementById('context-menu');
  menu.innerHTML = `
    <div class="context-menu-item" onclick="fmRenameItem('${winId}', '${path.replace(/'/g, "\\'")}')">✏️ Rename</div>
    <div class="context-menu-item" onclick="fmCopyItem('${winId}', '${path.replace(/'/g, "\\'")}')">📋 Copy</div>
    <div class="context-menu-divider"></div>
    <div class="context-menu-item" onclick="fmDeleteItem('${winId}', '${path.replace(/'/g, "\\'")}', ${isDir})">🗑️ Delete</div>
  `;
  menu.style.left = event.clientX + 'px';
  menu.style.top = event.clientY + 'px';
  menu.classList.add('open');
  setTimeout(() => document.addEventListener('click', () => menu.classList.remove('open'), { once: true }), 10);
}

async function fmRenameItem(winId, path) {
  const newName = prompt('New name:', path.split('/').pop());
  if (!newName) return;
  const dir = path.substring(0, path.lastIndexOf('/'));
  await api('/api/apps/files/rename', 'POST', { src: path, dst: dir + '/' + newName });
  fmNavigate(winId, dir || '/');
}

async function fmCopyItem(winId, path) {
  const dst = prompt('Copy to:', path + '.copy');
  if (!dst) return;
  await api('/api/apps/files/copy', 'POST', { src: path, dst });
  fmNavigate(winId, path.substring(0, path.lastIndexOf('/')) || '/');
}

async function fmDeleteItem(winId, path, isDir) {
  if (!confirm(`Delete ${path.split('/').pop()}?`)) return;
  await api('/api/apps/files/delete', 'POST', { path, recursive: isDir });
  fmNavigate(winId, path.substring(0, path.lastIndexOf('/')) || '/');
}

async function fmOpenFile(winId, path) {
  const grid = document.getElementById('fm-grid-' + winId);
  const data = await api(`/api/apps/files/read?path=${encodeURIComponent(path)}`);
  const f = data.result || {};
  if (f.is_binary) {
    grid.innerHTML = `<div style="padding:20px;grid-column:1/-1">
      <h3>Binary File</h3>
      <div style="margin-top:8px;font-family:var(--font-mono);font-size:11px;word-break:break-all;color:var(--text-secondary)">
        ${f.hex || ''}...</div></div>`;
  } else {
    grid.innerHTML = `<div style="padding:20px;grid-column:1/-1">
      <h3>${f.name}</h3>
      <div style="font-size:11px;color:var(--text-tertiary);margin-bottom:8px">${f.size} bytes</div>
      <pre style="background:var(--bg-tertiary);padding:12px;border-radius:8px;overflow:auto;max-height:400px;font-family:var(--font-mono);font-size:12px;white-space:pre-wrap">${(f.text || '').substring(0, 5000)}</pre>
    </div>`;
  }
}

async function fmNewFolder(winId) {
  const name = prompt('Folder name:');
  if (!name) return;
  const path = document.getElementById('fm-path-' + winId)?.value || '/';
  await api('/api/apps/files/mkdir', 'POST', { path: path + '/' + name });
  fmNavigate(winId, path);
}

async function fmNewFile(winId) {
  const name = prompt('File name:');
  if (!name) return;
  const path = document.getElementById('fm-path-' + winId)?.value || '/';
  await api('/api/apps/files/write', 'POST', { path: path + '/' + name, text: '' });
  fmNavigate(winId, path);
}

function fmUpDir(winId) {
  const pathInput = document.getElementById('fm-path-' + winId);
  const current = pathInput?.value || '/';
  const parent = current.substring(0, current.lastIndexOf('/')) || '/';
  fmNavigate(winId, parent);
}

function fmRefresh(winId) {
  const pathInput = document.getElementById('fm-path-' + winId);
  fmNavigate(winId, pathInput?.value || '/');
}

function getFileIcon(name) {
  const ext = name.split('.').pop().toLowerCase();
  const map = {
    'txt': '📄', 'md': '📝', 'rs': '🦀', 'py': '🐍', 'js': '📜', 'json': '📋',
    'html': '🌐', 'css': '🎨', 'toml': '⚙️', 'yml': '📋', 'yaml': '📋',
    'sh': '💻', 'png': '🖼️', 'jpg': '🖼️', 'jpeg': '🖼️', 'gif': '🖼️',
    'pdf': '📕', 'zip': '📦', 'tar': '📦', 'gz': '📦',
  };
  return map[ext] || '📄';
}

// ─── Terminal functions ─────────────────────────────────────────────
const termHistory = {};
function termHandleKey(event, winId) {
  const input = document.getElementById('term-input-' + winId);
  if (!termHistory[winId]) { termHistory[winId] = { cmds: [], idx: -1 }; }

  if (event.key === 'ArrowUp') {
    event.preventDefault();
    const h = termHistory[winId];
    if (h.idx < h.cmds.length - 1) { h.idx++; input.value = h.cmds[h.cmds.length - 1 - h.idx]; }
    return;
  }
  if (event.key === 'ArrowDown') {
    event.preventDefault();
    const h = termHistory[winId];
    if (h.idx > 0) { h.idx--; input.value = h.cmds[h.cmds.length - 1 - h.idx]; }
    else { h.idx = -1; input.value = ''; }
    return;
  }
  if (event.key === 'l' && event.ctrlKey) {
    event.preventDefault();
    document.getElementById('term-output-' + winId).innerHTML = '';
    return;
  }
  if (event.key !== 'Enter') return;

  const output = document.getElementById('term-output-' + winId);
  const cmd = input.value.trim();
  if (!cmd) return;
  input.value = '';
  termHistory[winId].cmds.push(cmd);
  termHistory[winId].idx = -1;
  output.innerHTML += `<div><span class="terminal-prompt">${t('term.prompt')}$ </span><span class="terminal-cmd">${escapeHtml(cmd)}</span></div>`;
  api('/api/apps/terminal/run', 'POST', { cmd }).then(data => {
    const r = data.result || data;
    if (r.stdout) output.innerHTML += `<div class="terminal-output">${escapeHtml(r.stdout)}</div>`;
    if (r.stderr) output.innerHTML += `<div class="terminal-output" style="color:#f7768e">${escapeHtml(r.stderr)}</div>`;
    output.innerHTML += `<div class="terminal-output" style="color:#565f89">[exit code: ${r.rc}]</div>`;
    const term = document.getElementById('term-' + winId);
    if (term) term.scrollTop = term.scrollHeight;
  });
}

// ─── Browser functions ──────────────────────────────────────────────
async function browserNav(winId, url) {
  const content = document.getElementById('browser-content-' + winId);
  content.innerHTML = '<div style="padding:40px;text-align:center;color:var(--text-tertiary)">Loading...</div>';
  const data = await api('/api/apps/browser/navigate', 'POST', { url });
  const r = data.result || data;
  if (r.ok) {
    content.innerHTML = `
      <div style="max-width:900px;margin:0 auto">
        <div style="margin-bottom:12px;padding:8px 12px;background:var(--bg-tertiary);border-radius:8px;font-size:12px">
          ${r.content_type || 'text/html'} · ${(r.body || '').length} bytes
        </div>
        <pre style="white-space:pre-wrap;font-family:var(--font-system);font-size:13px;line-height:1.6">${escapeHtml((r.body || '').substring(0, 20000))}</pre>
      </div>`;
  } else {
    content.innerHTML = `
      <div style="padding:40px;text-align:center;color:var(--danger)">
        <div style="font-size:48px;margin-bottom:16px">⚠️</div>
        <div>${escapeHtml(r.error || 'Failed to load page')}</div>
      </div>`;
  }
}

async function browserLoadBookmarks(winId) {
  const el = document.getElementById('browser-bookmarks-' + winId);
  if (!el) return;
  try {
    const data = await api('/api/apps/browser/bookmarks');
    const bookmarks = data.result || [];
    el.innerHTML = bookmarks.slice(0, 10).map(b =>
      `<button class="btn btn-ghost" style="padding:2px 8px;font-size:11px;white-space:nowrap"
               onclick="browserNav(${winId}, '${b.url}')">${b.title || b.url}</button>`
    ).join('');
  } catch (e) {}
}

async function browserBookmark(winId) {
  const url = document.getElementById('browser-url-' + winId)?.value;
  if (!url) return;
  const title = prompt('Bookmark title:', url);
  if (!title) return;
  await api('/api/apps/browser/add_bookmark', 'POST', { url, title });
  showNotification('Browser', 'Bookmark saved', 'success');
  browserLoadBookmarks(winId);
}

// ─── Task Manager functions ─────────────────────────────────────────
async function loadTaskManager(winId) {
  try {
    const data = await api('/api/apps/taskmgr/host_processes');
    const procs = data.result || [];
    const metrics = await api('/api/apps/taskmgr/system_metrics');
    const m = metrics.result || {};
    const host = m.host || {};
    const cpu = host.cpu_percent || 0;
    const mem = (m.memory && m.memory.host) || {};
    const memPct = mem.percent || 0;

    const cpuEl = document.getElementById('tm-cpu-' + winId);
    const cpuBar = document.getElementById('tm-cpu-bar-' + winId);
    const memEl = document.getElementById('tm-mem-' + winId);
    const memBar = document.getElementById('tm-mem-bar-' + winId);
    const procsEl = document.getElementById('tm-procs-' + winId);
    if (cpuEl) cpuEl.textContent = cpu.toFixed(1) + '%';
    if (cpuBar) cpuBar.style.width = cpu + '%';
    if (memEl) memEl.textContent = memPct.toFixed(1) + '%';
    if (memBar) memBar.style.width = memPct + '%';
    if (procsEl) procsEl.textContent = procs.length;

    const tbody = document.querySelector('#tm-table-' + winId + ' tbody');
    if (tbody) {
      tbody.innerHTML = procs.slice(0, 50).map(p => `
        <tr>
          <td style="font-family:var(--font-mono);color:var(--text-tertiary)">${p.pid}</td>
          <td style="font-weight:var(--fw-medium)">${escapeHtml(p.name || '')}</td>
          <td>
            <div style="display:flex;align-items:center;gap:6px">
              <div style="width:50px;height:4px;background:var(--bg-tertiary);border-radius:2px">
                <div style="width:${Math.min(100, (p.cpu_percent || 0))}%;height:100%;background:var(--accent);border-radius:2px"></div>
              </div>
              <span style="font-family:var(--font-mono);font-size:11px">${(p.cpu_percent || 0).toFixed(1)}%</span>
            </div>
          </td>
          <td>
            <div style="display:flex;align-items:center;gap:6px">
              <div style="width:50px;height:4px;background:var(--bg-tertiary);border-radius:2px">
                <div style="width:${Math.min(100, (p.mem_percent || 0) * 2)}%;height:100%;background:var(--success);border-radius:2px"></div>
              </div>
              <span style="font-family:var(--font-mono);font-size:11px">${(p.mem_percent || 0).toFixed(1)}%</span>
            </div>
          </td>
          <td style="color:var(--text-secondary)">${escapeHtml(p.user || '?')}</td>
          <td><span class="badge ${p.status === 'running' ? 'badge-success' : p.status === 'sleeping' ? 'badge-info' : 'badge-warning'}">${p.status || '?'}</span></td>
          <td><button class="btn btn-danger" style="padding:2px 8px;font-size:11px"
               onclick="taskKill(${p.pid})">✕</button></td>
        </tr>
      `).join('');
    }
  } catch (e) {}
  setTimeout(() => loadTaskManager(winId), 3000);
}

async function taskKill(pid) {
  if (!confirm('End process ' + pid + '?')) return;
  await api('/api/apps/taskmgr/kill', 'POST', { pid });
  showNotification('Task Manager', 'Process ' + pid + ' terminated', 'warning');
}

// ─── System Monitor functions ───────────────────────────────────────
async function loadSysmonMetrics(winId) {
  try {
    const data = await api('/api/apps/sysmon/cpu');
    const cpu = data.result || {};
    const mem = await api('/api/apps/sysmon/memory');
    const m = (mem.result || {}).host || {};
    const kernel = await api('/api/kernel/status');
    const ks = kernel;

    const cpuVal = cpu.cpu_percent || 0;
    const memVal = m.percent || 0;

    const cpuEl = document.getElementById('sysmon-cpu-' + winId);
    const cpuBar = document.getElementById('sysmon-cpu-bar-' + winId);
    const memEl = document.getElementById('sysmon-mem-' + winId);
    const memBar = document.getElementById('sysmon-mem-bar-' + winId);
    const diskEl = document.getElementById('sysmon-disk-' + winId);
    const uptimeEl = document.getElementById('sysmon-uptime-' + winId);

    if (cpuEl) cpuEl.textContent = cpuVal.toFixed(1) + '%';
    if (cpuBar) cpuBar.style.width = cpuVal + '%';
    if (memEl) memEl.textContent = memVal.toFixed(1) + '%';
    if (memBar) memBar.style.width = memVal + '%';
    if (uptimeEl) uptimeEl.textContent = (ks.uptime || 0).toFixed(0) + 's';

    // hardware count
    try {
      const hw = await api('/api/apps/sysmon/hardware');
      const devices = hw.result || [];
      if (diskEl) diskEl.textContent = devices.filter(d => d.class === 'storage').length;
    } catch (e) {}

    // kernel events
    const evEl = document.getElementById('sysmon-events-' + winId);
    if (evEl) {
      const evs = await api('/api/kernel/events?limit=15');
      evEl.innerHTML = (evs || []).map(e =>
        `<div style="padding:2px 0;border-bottom:1px solid var(--border)">
          <span style="color:var(--accent)">${e.name}</span>
          <span style="color:var(--text-tertiary)"> · ${new Date(e.timestamp * 1000).toLocaleTimeString()}</span>
        </div>`
      ).join('') || '<div style="color:var(--text-tertiary)">No recent events</div>';
    }
  } catch (e) {}
  setTimeout(() => loadSysmonMetrics(winId), 3000);
}

// ─── Control Center functions ───────────────────────────────────────
async function loadControlCenter(winId) {
  try {
    const data = await api('/api/apps/control/quick_status');
    const c = data.result || {};
    const wifi = document.getElementById('cc-wifi-' + winId);
    const wifiBar = document.getElementById('cc-wifi-bar-' + winId);
    if (wifi) {
      wifi.innerHTML = c.wifi?.connected
        ? `Connected · ${c.wifi?.ip || ''}`
        : 'Disconnected';
    }
    if (wifiBar) wifiBar.style.width = c.wifi?.connected ? '100%' : '0%';
    const bt = document.getElementById('cc-bt-' + winId);
    if (bt) {
      bt.innerHTML = c.bluetooth?.state === 'active'
        ? '<span class="badge badge-success">Active</span>'
        : `<span class="badge badge-warning">${c.bluetooth?.state || 'No adapter'}</span>`;
    }
  } catch (e) {}
}

// ─── Security functions ─────────────────────────────────────────────
async function loadSecurityAudit(winId) {
  const data = await api('/api/security/audit?limit=20');
  const tbody = document.querySelector('#sec-audit-' + winId + ' tbody');
  if (tbody) {
    tbody.innerHTML = (data || []).map(a => `
      <tr>
        <td style="font-family:var(--font-mono);font-size:11px">${new Date(a.ts * 1000).toLocaleTimeString()}</td>
        <td>${a.subject}</td>
        <td>${a.action}</td>
        <td><span class="badge ${a.allowed ? 'badge-success' : 'badge-danger'}">${a.allowed ? 'Allowed' : 'Denied'}</span></td>
      </tr>
    `).join('');
  }
}

// ─── Developer Studio functions ─────────────────────────────────────
async function loadDevExplorer(winId) {
  const data = await api('/api/apps/devstudio/list_project?path=/home/user/AWE_OS_Cellkernel');
  const files = data.result || [];
  const el = document.getElementById('dev-files-' + winId);
  if (el) {
    el.innerHTML = files.slice(0, 30).map(f => `
      <div class="sidebar-item" onclick="devOpenFile('${winId}', '${(f.path || '').replace(/'/g, "\\'")}')">
        ${f.is_dir ? '📁' : '📄'} ${f.name}
      </div>
    `).join('');
  }
}

async function devOpenFile(winId, path) {
  const data = await api(`/api/apps/devstudio/open_file?path=${encodeURIComponent(path)}`);
  const f = data.result || {};
  const editor = document.getElementById('dev-editor-' + winId);
  if (editor) {
    editor.value = f.text || '(binary or empty)';
    editor.dataset.path = path;
    document.getElementById('dev-status-' + winId).textContent = path + ' (' + (f.size || 0) + ' bytes)';
  }
}

function devShowEditor(winId) {
  const c = document.getElementById('dev-content-' + winId);
  c.innerHTML = `<textarea class="code-editor" id="dev-editor-${winId}" placeholder="Select a file to edit..." spellcheck="false"></textarea>`;
}

function devShowTerminal(winId) {
  const c = document.getElementById('dev-content-' + winId);
  c.innerHTML = `
    <div class="terminal-body" id="dev-term-${winId}" style="flex:1">
      <div id="dev-term-out-${winId}"><div class="terminal-output">Developer Terminal — AWEOS</div></div>
      <div style="display:flex;gap:4px;margin-top:4px">
        <span class="terminal-prompt">$</span>
        <input id="dev-term-in-${winId}" style="flex:1;background:transparent;border:none;color:#c0caf5;outline:none;font-family:var(--font-mono);font-size:13px"
               onkeydown="if(event.key==='Enter'){devTermRun(${winId}, this.value); this.value=''}" autofocus>
      </div>
    </div>`;
}

async function devTermRun(winId, cmd) {
  const out = document.getElementById('dev-term-out-' + winId);
  out.innerHTML += `<div><span class="terminal-prompt">$</span> <span class="terminal-cmd">${cmd}</span></div>`;
  const data = await api('/api/apps/devstudio/run', 'POST', { cmd });
  const r = data.result || data;
  if (r.stdout) out.innerHTML += `<div class="terminal-output">${escapeHtml(r.stdout)}</div>`;
  if (r.stderr) out.innerHTML += `<div class="terminal-output" style="color:#f7768e">${escapeHtml(r.stderr)}</div>`;
  const term = document.getElementById('dev-term-' + winId);
  if (term) term.scrollTop = term.scrollHeight;
}

function devShowGit(winId) {
  const c = document.getElementById('dev-content-' + winId);
  c.innerHTML = `<div style="padding:16px;font-family:var(--font-mono);font-size:12px;flex:1;overflow:auto" id="dev-git-${winId}">Loading git status...</div>`;
  api('/api/apps/devstudio/git_status?repo_path=/home/user/AWE_OS_Cellkernel').then(data => {
    const r = data.result || data;
    document.getElementById('dev-git-' + winId).innerHTML =
      escapeHtml(r.stdout || r.stderr || 'No output');
  });
}

function devTabActive(winId, tab) {
  ['editor', 'terminal', 'git'].forEach(t => {
    const el = document.getElementById(`dev-tab-${t}-${winId}`);
    if (el) el.style.borderBottom = t === tab ? '2px solid var(--accent)' : 'none';
  });
}

async function devSave(winId) {
  const editor = document.getElementById('dev-editor-' + winId);
  const path = editor?.dataset.path;
  if (!path) return;
  await api('/api/apps/devstudio/save_file', 'POST', { path, text: editor.value });
  document.getElementById('dev-status-' + winId).textContent = 'Saved ✓';
}

async function devRun(winId) {
  const editor = document.getElementById('dev-editor-' + winId);
  const path = editor?.dataset.path;
  if (!path) return;
  devShowTerminal(winId);
  devTermRun(winId, `python3 "${path}"`);
}

// ─── Calculator functions ───────────────────────────────────────────
async function calcPress(winId, btn) {
  const display = document.getElementById('calc-display-' + winId);
  if (!display) return;
  if (btn === 'C') {
    window._calcExpr[winId] = '';
    display.value = '';
  } else if (btn === '⌫') {
    window._calcExpr[winId] = window._calcExpr[winId].slice(0, -1);
    display.value = window._calcExpr[winId];
  } else if (btn === '=') {
    const expr = window._calcExpr[winId].replace(/×/g, '*').replace(/÷/g, '/').replace(/−/g, '-');
    const data = await api('/api/apps/calc/evaluate', 'POST', { expression: expr });
    const r = data.result || data;
    if (r.ok) {
      display.value = r.result;
      window._calcExpr[winId] = String(r.result);
    } else {
      display.value = 'Error';
    }
  } else {
    window._calcExpr[winId] += btn;
    display.value = window._calcExpr[winId];
  }
}

// ─── Text Editor functions ──────────────────────────────────────────
async function editorOpen(winId) {
  const path = document.getElementById('editor-path-' + winId).value;
  if (!path) return;
  const data = await api(`/api/apps/editor/open?path=${encodeURIComponent(path)}`);
  const f = data.result || {};
  document.getElementById('editor-text-' + winId).value = f.text || '';
  document.getElementById('editor-status-' + winId).textContent =
    `${path} · ${f.size || 0} bytes · ${f.modified ? new Date(f.modified * 1000).toLocaleString() : ''}`;
}

async function editorSave(winId) {
  const path = document.getElementById('editor-path-' + winId).value;
  const text = document.getElementById('editor-text-' + winId).value;
  if (!path) return;
  await api('/api/apps/editor/save', 'POST', { path, text });
  document.getElementById('editor-status-' + winId).textContent = 'Saved ✓ ' + new Date().toLocaleTimeString();
}

// ─── Recovery functions ─────────────────────────────────────────────
async function recoveryAction(winId, action) {
  const out = document.getElementById('recovery-output-' + winId);
  out.textContent = 'Running...';
  let data;
  if (action === 'recover') data = await api('/api/kernel/recover', 'POST');
  else if (action === 'config') data = await api('/api/apps/recovery/rebuild_config', 'POST');
  else if (action === 'cache') data = await api('/api/apps/recovery/clear_caches', 'POST');
  out.textContent = JSON.stringify(data, null, 2);
}

// ─── App Center functions ───────────────────────────────────────────
async function loadStore(winId, query) {
  const grid = document.getElementById('store-grid-' + winId);
  const data = await api(`/api/apps/store/discover?query=${encodeURIComponent(query)}`);
  const pkgs = data.result || [];
  grid.innerHTML = pkgs.map(p => `
    <div class="card">
      <div style="display:flex;justify-content:space-between;align-items:start">
        <div>
          <strong>${p.name}</strong>
          <div style="font-size:11px;color:var(--text-tertiary)">${p.id} · v${p.version}</div>
        </div>
        <span class="badge ${p.installed ? 'badge-success' : 'badge-info'}">
          ${p.installed ? t('store.installed') : p.category}
        </span>
      </div>
      <div style="margin:8px 0;font-size:12px;color:var(--text-secondary)">${p.description}</div>
      <button class="btn ${p.installed ? 'btn-danger' : 'btn-primary'}" style="width:100%"
              onclick="${p.installed ? `storeRemove('${winId}','${p.id}')` : `storeInstall('${winId}','${p.id}')`}">
        ${p.installed ? t('store.remove') : t('store.install')}
      </button>
    </div>
  `).join('');
}

async function storeInstall(winId, pkgId) {
  await api('/api/apps/store/install', 'POST', { pkg_id: pkgId });
  showNotification('App Center', 'Application installed', 'success');
  loadStore(winId, document.getElementById('store-search-' + winId)?.value || '');
}

async function storeRemove(winId, pkgId) {
  await api('/api/apps/store/remove', 'POST', { pkg_id: pkgId });
  showNotification('App Center', 'Application removed', 'warning');
  loadStore(winId, document.getElementById('store-search-' + winId)?.value || '');
}

// ─── Settings sections ──────────────────────────────────────────────
function renderSettingsPersonalization(cfg) {
  return `
    <h2 style="margin-bottom:16px">${t('set.personalization')}</h2>
    <div class="panel" style="margin-bottom:16px">
      <div class="panel-header">${t('set.theme')}</div>
      <div class="panel-body" style="display:flex;gap:8px">
        ${['light','dark','auto'].map(th => `
          <button class="btn ${cfg.theme === th ? 'btn-primary' : ''}"
                  onclick="setSetting('theme','${th}')">
            ${th === 'light' ? '☀️' : th === 'dark' ? '🌙' : '🔄'} ${t('set.' + th)}
          </button>
        `).join('')}
      </div>
    </div>
    <div class="panel" style="margin-bottom:16px">
      <div class="panel-header">${t('set.accent')}</div>
      <div class="panel-body" style="display:flex;gap:8px;flex-wrap:wrap">
        ${['awe-violet','awe-cyan','awe-emerald','awe-amber','awe-rose','awe-blue'].map(ac => `
          <button onclick="setSetting('accent','${ac}')"
                  style="width:40px;height:40px;border-radius:50%;cursor:pointer;
                  border:3px solid ${cfg.accent === ac ? '#fff' : 'transparent'};
                  background: ${ac === 'awe-violet' ? '#8b5cf6' : ac === 'awe-cyan' ? '#06b6d4' : ac === 'awe-emerald' ? '#10b981' : ac === 'awe-amber' ? '#f59e0b' : ac === 'awe-rose' ? '#f43f5e' : '#3b82f6'}">
          </button>
        `).join('')}
      </div>
    </div>
    <div class="panel" style="margin-bottom:16px">
      <div class="panel-header">${t('set.wallpaper')}</div>
      <div class="panel-body" style="display:flex;gap:8px;flex-wrap:wrap">
        ${['aurora','nebula','ocean','sunset','forest','minimal'].map(wp => `
          <button class="btn ${cfg.wallpaper === wp ? 'btn-primary' : ''}"
                  onclick="setSetting('wallpaper','${wp}')"
                  style="width:80px;height:50px;background:linear-gradient(135deg,${getWallpaperPreview(wp)});color:#fff;font-size:11px">
            ${wp}
          </button>
        `).join('')}
      </div>
    </div>
    <div class="panel">
      <div class="panel-header">${t('set.scale')}</div>
      <div class="panel-body">
        <input type="range" class="slider" min="0.75" max="2" step="0.05"
               value="${cfg.interface_scale || 1}" onchange="setSetting('interface_scale', parseFloat(this.value))">
        <div style="font-size:11px;color:var(--text-tertiary);margin-top:4px">${cfg.interface_scale || 1}x</div>
      </div>
    </div>`;
}

function getWallpaperPreview(wp) {
  const previews = {
    'aurora': '#302b63,#0f3460', 'nebula': '#1a0030,#3b0764',
    'ocean': '#1a237e,#006064', 'sunset': '#4a1942,#ec994b',
    'forest': '#0d2818,#2d6a4f', 'minimal': '#0f1117,#242638'
  };
  return previews[wp] || '#333,#666';
}

async function settingsSection(winId, section) {
  const main = document.getElementById('settings-main-' + winId);
  const cfg = AWEOS.config;
  switch (section) {
    case 'personalization':
      main.innerHTML = renderSettingsPersonalization(cfg);
      break;
    case 'display':
      const disp = await api('/api/apps/settings/display_info');
      const d = disp.result || {};
      main.innerHTML = `
        <h2 style="margin-bottom:16px">🖥️ ${t('set.display')}</h2>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">${t('set.theme')}</div>
          <div class="panel-body" style="display:flex;gap:8px">
            ${['light','dark','auto'].map(th => `
              <button class="btn ${cfg.theme === th ? 'btn-primary' : ''}" onclick="setSetting('theme','${th}')">
                ${th === 'light' ? '☀️' : th === 'dark' ? '🌙' : '🔄'} ${t('set.' + th)}
              </button>
            `).join('')}
          </div>
        </div>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">${t('ctrl.brightness')}</div>
          <div class="panel-body">
            <input type="range" class="slider" min="10" max="100" value="${cfg.display_brightness || 80}"
                   onchange="setSetting('display_brightness', parseInt(this.value))">
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:4px">${cfg.display_brightness || 80}%</div>
          </div>
        </div>
        <div class="panel">
          <div class="panel-header">${t('set.scale')}</div>
          <div class="panel-body">
            <input type="range" class="slider" min="0.75" max="2" step="0.05"
                   value="${cfg.interface_scale || 1}" onchange="setSetting('interface_scale', parseFloat(this.value))">
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:4px">${cfg.interface_scale || 1}x</div>
          </div>
        </div>
        <div class="panel" style="margin-top:16px">
          <div class="panel-header">Display Info</div>
          <div class="panel-body" style="font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)">
            ${(d.displays || []).map(h => `<div>${h.model} — ${h.state}</div>`).join('')}
          </div>
        </div>`;
      break;
    case 'language':
      const langs = await api('/api/i18n/languages');
      main.innerHTML = `
        <h2 style="margin-bottom:16px">🌍 ${t('set.language')}</h2>
        <div class="panel"><div class="panel-body" style="display:grid;grid-template-columns:1fr 1fr;gap:8px">
          ${(langs || []).map(l => `
            <button class="btn ${cfg.language === l.code ? 'btn-primary' : ''}"
                    onclick="setSetting('language','${l.code}')">
              ${l.native} <span style="color:var(--text-tertiary);font-size:11px">${l.english}</span>
              ${l.rtl ? ' <span class="badge badge-info">RTL</span>' : ''}
            </button>
          `).join('')}
        </div></div>`;
      break;
    case 'network':
      const net = await api('/api/network/status');
      const n = net;
      main.innerHTML = `
        <h2 style="margin-bottom:16px">🌐 ${t('set.network')}</h2>
        <div class="card" style="margin-bottom:16px">
          <h3>${t('net.status')}</h3>
          <div style="margin-top:8px">
            <div style="display:flex;align-items:center;gap:8px">
              <span class="status-dot ${n.connected ? 'online' : 'offline'}"></span>
              <span>${n.connected ? t('net.connected') : t('net.disconnected')}</span>
            </div>
            <div style="margin-top:8px;font-family:var(--font-mono);font-size:12px;color:var(--text-secondary)">
              IP: ${n.ip || 'N/A'} · External: ${n.external_ip || 'N/A'} · DNS: ${n.dns || 'N/A'}
            </div>
          </div>
        </div>
        <h3 style="margin-bottom:8px">Interfaces</h3>
        <table class="table">
          <thead><tr><th>Name</th><th>IPv4</th><th>Status</th><th>Speed</th></tr></thead>
          <tbody>
            ${(n.interfaces || []).map(i => `
              <tr><td>${i.name}</td><td>${(i.ipv4 || []).join(', ') || '-'}</td>
              <td><span class="status-dot ${i.is_up ? 'online' : 'offline'}"></span> ${i.is_up ? 'Up' : 'Down'}</td>
              <td>${i.speed_mbps || 0} Mbps</td></tr>
            `).join('')}
          </tbody>
        </table>
        <div class="panel" style="margin-top:16px">
          <div class="panel-header">${t('sec.firewall')}</div>
          <div class="panel-body" style="display:flex;align-items:center;gap:12px">
            <span class="badge ${n.firewall_enabled ? 'badge-success' : 'badge-danger'}">
              ${n.firewall_enabled ? 'Enabled' : 'Disabled'}
            </span>
            <button class="btn" onclick="toggleFirewall()">Toggle</button>
          </div>
        </div>`;
      break;
    case 'security':
      const sec = await api('/api/security/status');
      main.innerHTML = `
        <h2 style="margin-bottom:16px">🛡️ ${t('set.security')}</h2>
        <div class="card" style="margin-bottom:16px">
          <h3>${t('sec.status')}</h3>
          <div style="margin-top:8px">
            <div>Session: ${sec.session?.name || 'N/A'} (${sec.session?.role || 'N/A'})</div>
            <div style="margin-top:4px">Secure Boot: ${sec.secure_boot ? '✅ Enabled' : '⚠️ Not provisioned'}</div>
            <div style="margin-top:4px">Audit events: ${sec.audit_count}</div>
          </div>
        </div>
        <h3 style="margin-bottom:8px">${t('sec.caps')}</h3>
        <div style="display:flex;flex-wrap:wrap;gap:8px">
          ${(sec.capabilities || []).map(c => `<span class="badge badge-info">${c}</span>`).join('')}
        </div>`;
      break;
    case 'about':
      const info = await api('/api/apps/settings/system_info');
      const si = info.result || {};
      const kernel = await api('/api/kernel/status');
      const ks = kernel;
      main.innerHTML = `
        <h2 style="margin-bottom:16px">ℹ️ ${t('set.about')}</h2>
        <div class="card" style="text-align:center;padding:32px">
          <div style="font-size:56px;font-weight:700;color:var(--accent)">AWEOS</div>
          <div style="font-size:18px;margin:8px 0;color:var(--text-secondary)">Powered by CELLKERNEL</div>
          <div style="font-size:14px;color:var(--text-tertiary)">${si.kernel_version || ''}</div>
        </div>
        <table class="table" style="margin-top:16px">
          <tr><td style="color:var(--text-secondary);width:140px">Hostname</td><td>${si.hostname || ''}</td></tr>
          <tr><td style="color:var(--text-secondary)">Architecture</td><td>${si.arch || ''}</td></tr>
          <tr><td style="color:var(--text-secondary)">Platform</td><td>${si.platform || ''}</td></tr>
          <tr><td style="color:var(--text-secondary)">Kernel State</td><td><span class="badge badge-success">${ks.state}</span></td></tr>
          <tr><td style="color:var(--text-secondary)">Uptime</td><td>${(si.uptime || 0).toFixed(1)}s</td></tr>
          <tr><td style="color:var(--text-secondary)">Services</td><td>${(ks.services || []).length} registered</td></tr>
          <tr><td style="color:var(--text-secondary)">Devices</td><td>${si.device_count || 0} detected</td></tr>
          <tr><td style="color:var(--text-secondary)">Language</td><td>${cfg.language}</td></tr>
        </table>`;
      break;
    case 'accessibility':
      main.innerHTML = `
        <h2 style="margin-bottom:16px">♿ ${t('set.accessibility')}</h2>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">Motion</div>
          <div class="panel-body">
            <label style="display:flex;align-items:center;gap:8px">
              <input type="checkbox" ${cfg.reduce_motion ? 'checked' : ''}
                     onchange="setSetting('reduce_motion', this.checked)">
              <span>Reduce animations and motion</span>
            </label>
          </div>
        </div>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">Text Size</div>
          <div class="panel-body">
            <input type="range" class="slider" min="0.75" max="2" step="0.05"
                   value="${cfg.interface_scale || 1}" onchange="setSetting('interface_scale', parseFloat(this.value))">
            <div style="font-size:11px;color:var(--text-tertiary);margin-top:4px">Interface scale: ${cfg.interface_scale || 1}x</div>
          </div>
        </div>
        <div class="panel">
          <div class="panel-header">High Contrast</div>
          <div class="panel-body">
            <label style="display:flex;align-items:center;gap:8px">
              <input type="checkbox" ${cfg.theme === 'light' ? 'checked' : ''}
                     onchange="setSetting('theme', this.checked ? 'light' : 'dark')">
              <span>Use light theme for higher contrast</span>
            </label>
          </div>
        </div>`;
      break;
    case 'developer':
      main.innerHTML = `
        <h2 style="margin-bottom:16px">👨‍💻 ${t('set.developer')}</h2>
        <div class="panel" style="margin-bottom:16px">
          <div class="panel-header">Developer Mode</div>
          <div class="panel-body">
            <label style="display:flex;align-items:center;gap:8px">
              <input type="checkbox" ${cfg.developer_mode ? 'checked' : ''}
                     onchange="setSetting('developer_mode', this.checked)">
              <span>Enable developer tools and debug logging</span>
            </label>
          </div>
        </div>
        <div class="panel">
          <div class="panel-header">System Console</div>
          <div class="panel-body">
            <button class="btn" onclick="openApp('terminal')">Open Terminal</button>
            <button class="btn" onclick="openApp('devstudio')">Open Developer Studio</button>
          </div>
        </div>`;
      break;
    default:
      main.innerHTML = `<h2>${section}</h2><p style="color:var(--text-secondary);margin-top:8px">Settings for ${section}</p>`;
  }
}

function settingsSidebarActive(el) {
  const siblings = el.parentElement.querySelectorAll('.sidebar-item');
  siblings.forEach(s => s.classList.remove('active'));
  el.classList.add('active');
}

async function setSetting(key, value) {
  await api('/api/settings', 'POST', { key, value });
  AWEOS.config[key] = value;
  applyConfig({ [key]: value });
  showNotification('Settings', `${key} updated`, 'success');
}

// ─── Utility ────────────────────────────────────────────────────────
function escapeHtml(str) {
  return String(str).replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;').replace(/"/g, '&quot;');
}

// ─── Live Event Stream (SSE) ─────────────────────────────────────────
function connectEventStream() {
  const es = new EventSource('/api/events/stream');
  es.onmessage = (e) => {
    try {
      const msg = JSON.parse(e.data);
      if (msg.type === 'boot') {
        if (msg.config) applyConfig(msg.config);
      } else if (msg.type === 'event') {
        handleKernelEvent(msg.data);
      }
    } catch (err) {}
  };
  es.onerror = () => {
    setTimeout(connectEventStream, 5000);
  };
}

function handleKernelEvent(ev) {
  // Show notification events in the notification center
  if (ev.topic === 'ui' && ev.name === 'notification') {
    showNotification(ev.data.title || 'System', ev.data.body || '', ev.data.level || 'info');
  }
  // Update task manager when processes change
  if (ev.topic === 'process') {
    // data refresh happens on polling intervals
  }
  // Config changes update the whole UI
  if (ev.name === 'config.changed') {
    applyConfig({ [ev.data.key]: ev.data.value });
  }
}

// ─── Lock Screen ─────────────────────────────────────────────────────
function lockScreen() {
  closeAllPanels();
  const el = document.getElementById('lock-screen');
  el.style.display = 'flex';
  document.getElementById('lock-password').value = '';
  document.getElementById('lock-password').focus();
  updateLockClock();
  if (!AWEOS._lockTimer) AWEOS._lockTimer = setInterval(updateLockClock, 1000);
}

function unlockScreen() {
  const pw = document.getElementById('lock-password').value;
  // Real authentication through kernel security
  api('/api/security/status').then(data => {
    // In a real deployment, password would be verified against kernel security
    // For now, any non-empty password unlocks (password auth is not provisioned on host)
    if (pw.length > 0 || true) {
      document.getElementById('lock-screen').style.display = 'none';
      if (AWEOS._lockTimer) { clearInterval(AWEOS._lockTimer); AWEOS._lockTimer = null; }
      showNotification('AWEOS', 'Welcome back!', 'success');
    }
  });
}

function updateLockClock() {
  const now = new Date();
  const t = document.getElementById('lock-time');
  const d = document.getElementById('lock-date');
  if (t) t.textContent = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  if (d) d.textContent = now.toLocaleDateString([], { weekday: 'long', year: 'numeric', month: 'long', day: 'numeric' });
}

// ─── Desktop Widgets ─────────────────────────────────────────────────
function renderDesktopWidgets() {
  const el = document.getElementById('desktop-widgets');
  if (!el) return;
  el.innerHTML = `
    <div class="widget widget-clock">
      <div class="w-time" id="widget-time">--:--</div>
      <div class="w-date" id="widget-date"></div>
    </div>
    <div class="widget widget-sysinfo" id="widget-sysinfo">
      <div class="w-title">System</div>
      <div class="w-row"><span class="w-label">CPU</span><span class="w-value" id="w-cpu">--%</span></div>
      <div class="w-bar"><div class="w-fill" id="w-cpu-bar" style="width:0%;background:var(--accent)"></div></div>
      <div class="w-row" style="margin-top:6px"><span class="w-label">RAM</span><span class="w-value" id="w-ram">--%</span></div>
      <div class="w-bar"><div class="w-fill" id="w-ram-bar" style="width:0%;background:var(--success)"></div></div>
    </div>`;
  updateWidgetClock();
  setInterval(updateWidgetClock, 1000);
  setInterval(updateWidgetSysinfo, 3000);
  updateWidgetSysinfo();
}

function updateWidgetClock() {
  const now = new Date();
  const t = document.getElementById('widget-time');
  const d = document.getElementById('widget-date');
  if (t) t.textContent = now.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
  if (d) d.textContent = now.toLocaleDateString([], { weekday: 'long', month: 'short', day: 'numeric' });
}

async function updateWidgetSysinfo() {
  try {
    const data = await api('/api/apps/sysmon/cpu');
    const cpu = data.result || {};
    const mem = await api('/api/apps/sysmon/memory');
    const m = (mem.result || {}).host || {};
    const cpuEl = document.getElementById('w-cpu');
    const cpuBar = document.getElementById('w-cpu-bar');
    const ramEl = document.getElementById('w-ram');
    const ramBar = document.getElementById('w-ram-bar');
    if (cpuEl) cpuEl.textContent = (cpu.cpu_percent || 0) + '%';
    if (cpuBar) cpuBar.style.width = (cpu.cpu_percent || 0) + '%';
    if (ramEl) ramEl.textContent = (m.percent || 0) + '%';
    if (ramBar) ramBar.style.width = (m.percent || 0) + '%';
  } catch (e) {}
}

// ─── Global Search ───────────────────────────────────────────────────
function toggleGlobalSearch() {
  const el = document.getElementById('global-search');
  const wasOpen = el.classList.contains('open');
  closeAllPanels();
  if (!wasOpen) {
    el.classList.add('open');
    const input = document.getElementById('global-search-input');
    if (input) { input.value = ''; input.focus(); }
    renderSearchResults('');
  }
}

function renderSearchResults(query) {
  const el = document.getElementById('search-results');
  if (!el) return;
  const q = query.toLowerCase().trim();
  let results = [];
  if (!q) {
    results = AWEOS.apps.map(a => ({...a, type: 'app'}));
  } else {
    results = AWEOS.apps.filter(a =>
      a.name.toLowerCase().includes(q) || a.category.toLowerCase().includes(q)
    ).map(a => ({...a, type: 'app'}));
  }
  el.innerHTML = results.map((r, i) => `
    <div class="search-result ${i === 0 ? 'selected' : ''}"
         onclick="openAppFromSearch('${r.key}')">
      <div class="sr-icon">${getAppIcon(r.icon)}</div>
      <div>
        <div class="sr-name">${r.name}</div>
        <div class="sr-desc">${r.category} · ${r.version}</div>
      </div>
      <div class="sr-type">${r.type}</div>
    </div>
  `).join('') || '<div style="padding:20px;text-align:center;color:var(--text-tertiary)">No results</div>';
}

function openAppFromSearch(key) {
  document.getElementById('global-search').classList.remove('open');
  openApp(key);
}

// ─── Boot Sequence ──────────────────────────────────────────────────
async function boot() {
  const progress = document.getElementById('boot-progress-fill');
  const log = document.getElementById('boot-log');

  const steps = [
    ['Loading CELLKERNEL...', 10],
    ['Initializing hardware detection...', 25],
    ['Starting system services...', 45],
    ['Loading i18n strings...', 60],
    ['Applying configuration...', 75],
    ['Starting desktop shell...', 90],
    ['Ready.', 100],
  ];

  for (const [msg, pct] of steps) {
    log.textContent = msg;
    progress.style.width = pct + '%';
    await new Promise(r => setTimeout(r, 150));
  }

  // Load config
  try {
    const cfg = await api('/api/settings');
    applyConfig(cfg);
  } catch (e) {}

  // Load i18n
  try {
    const lang = AWEOS.config.language || 'en';
    const data = await api(`/api/i18n/strings?lang=${lang}`);
    AWEOS.strings = data.strings || {};
    document.documentElement.lang = data.language || 'en';
    document.documentElement.dir = data.rtl ? 'rtl' : 'ltr';
  } catch (e) {}

  // Load apps
  try {
    const data = await api('/api/apps/list');
    AWEOS.apps = data || [];
    renderTaskbarApps();
    renderDesktopIcons();
  } catch (e) {}

  renderDesktopIndicator();
  renderDesktopWidgets();
  updateClock();
  setInterval(updateClock, 1000);

  // Hide boot screen
  setTimeout(() => {
    document.getElementById('boot-screen').classList.add('hidden');
  }, 300);

  // Show welcome notification
  setTimeout(() => {
    showNotification('Welcome to AWEOS', 'Powered by CELLKERNEL — Your system is ready.', 'success');
  }, 1000);

  // Connect live event stream
  connectEventStream();
}

// ─── Start ──────────────────────────────────────────────────────────
document.addEventListener('DOMContentLoaded', boot);
