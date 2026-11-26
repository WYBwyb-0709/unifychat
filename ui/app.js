'use strict';
// UnifyChat 渲染层（原生 JS，Tauri invoke 胶水层 + 浏览器 mock）
const $ = (id) => document.getElementById(id);
const state = { sessions: [], providerStatus: [], current: null, filter: { provider: '', query: '' } };

const PROVIDER_LABEL = { codebuddy: 'CodeBuddy', trae: 'Trae', dsh: 'DSH', opencode: 'OpenCode' };

// ---- Tauri 桥接：withGlobalTauri 模式下 window.__TAURI__.core.invoke ----
function makeInvokeApi() {
  const invoke = window.__TAURI__.core.invoke;
  return {
    scan: () => invoke('scan'),
    listSessions: (filter) => invoke('list_sessions', { provider: filter && filter.provider ? filter.provider : null }),
    search: (q) => invoke('search', { q }),
    getSession: (id) => invoke('get_session', { id }),
    resume: (id) => invoke('resume', { id }),
    exportMd: (id) => invoke('export_md', { id }),
    copyContext: (id) => invoke('copy_context', { id }),
    inject: (payload) => invoke('inject', { id: payload.id, target: payload.target, task: payload.task || null }),
    cloudDecide: (payload) => invoke('cloud_decide', { id: payload.id, action: payload.action }),
    listFiles: () => invoke('list_files'),
    settingsGet: () => invoke('settings_get'),
    settingsSet: (patch) => invoke('settings_set', {
      traeKey: patch.traeKey || null, cmdCodebuddy: patch.cmdCodebuddy || null,
      cmdOpencode: patch.cmdOpencode || null, cmdDsh: patch.cmdDsh || null,
      workbuddyCookie: patch.workbuddyCookie || null,
    }),
    openExternal: (url) => invoke('open_external', { url }),
    openPath: (p) => invoke('open_path', { path: p }),
    providerStatus: () => invoke('provider_status'),
    onSessionsUpdated: () => { }, // Rust 端 10s 轮询 + 前端定时刷新
  };
}
// 浏览器预览/开发模式：无 Tauri 时启用 mock
if (typeof window.__TAURI__ === 'undefined') window.unify = createMockApi();
else window.unify = makeInvokeApi();

function createMockApi() {
  const now = Date.now();
  const sessions = [
    { id: 'codebuddy:sess-a1', provider: 'codebuddy', nativeId: 'sess-a1', projectPath: 'D:\\work\\my-app', projectKind: 'workspace', title: '帮我搭一个 React 项目', startedAt: now - 86400000, updatedAt: now - 3600000, messageCount: 4, cloudStatus: 'none' },
    { id: 'dsh:dsh-001', provider: 'dsh', nativeId: 'dsh-001', projectPath: 'D:\\work\\spider', projectKind: 'workspace', title: '用 Python 写一个爬虫', startedAt: now - 172800000, updatedAt: now - 7200000, messageCount: 3, cloudStatus: 'none' },
    { id: 'opencode:oc-001', provider: 'opencode', nativeId: 'oc-001', projectPath: 'D:\\work\\api', projectKind: 'workspace', title: '设计 REST API', startedAt: now - 432000000, updatedAt: now - 10800000, messageCount: 2, cloudStatus: 'none' },
    { id: 'trae:trae-enc-1', provider: 'trae', nativeId: 'trae-enc-1', projectPath: 'D:\\work\\mall', projectKind: 'workspace', title: 'SOLO：搭建商城后端（云端任务）', startedAt: now - 864000000, updatedAt: now - 1800000, messageCount: 2, cloudStatus: 'interrupted', cloudUrl: 'https://solo.trae.cn/task/123' },
    { id: 'codebuddy:sess-wb1', provider: 'codebuddy', nativeId: 'sess-wb1', projectPath: 'D:\\work\\mall-admin', projectKind: 'project', projectName: '商城重构', title: '把商城首页的接口换成 v2', startedAt: now - 388800000, updatedAt: now - 7200000, messageCount: 4, cloudStatus: 'none' },
  ];
  const msgs = {
    'codebuddy:sess-a1': [
      { seq: 0, role: 'user', ts: now - 86400000, text: '帮我搭一个 React 项目', blocks: [] },
      { seq: 1, role: 'assistant', ts: now - 86399000, text: '好的，我来创建项目结构。', blocks: [{ type: 'tool_use', name: 'create_file', input: { path: 'package.json' } }] },
      { seq: 2, role: 'user', ts: now - 86300000, text: '继续，加上路由', blocks: [] },
      { seq: 3, role: 'assistant', ts: now - 86200000, text: '已添加 react-router 配置。', blocks: [] },
    ],
    'trae:trae-enc-1': [
      { seq: 0, role: 'user', ts: now - 864000000, text: '用 Node + Express 搭建商城后端，产物输出到云端任务', blocks: [] },
      { seq: 1, role: 'assistant', ts: now - 860000000, text: '任务执行中…抱歉，积分不足，任务已中断。', blocks: [] },
    ],
  };
  return {
    scan: async () => mockList(),
    listSessions: async (f) => mockList(f),
    search: async (q) => sessions.filter((s) => s.title.includes(q)).map((s) => ({ session: s, snippet: q })),
    getSession: async (id) => ({ session: sessions.find((s) => s.id === id), messages: msgs[id] || [{ seq: 0, role: 'user', text: '（mock 消息）', blocks: [] }], files: id.includes('trae') ? [{ id: 'choice:x', origin: 'choice', status: 'need-choice', remotePath: 'https://solo.trae.cn/task/123', error: '云端任务疑似因积分不足中断，产物可能未生成，请选择处理方式', localPath: '' }] : [] }),
    resume: async () => ({ ok: true, mode: 'gui' }),
    exportMd: async () => ({ ok: true, path: 'C:\\Users\\me\\Downloads\\export.md' }),
    copyContext: async () => ({ ok: true, length: 2048 }),
    inject: async (p) => ({ ok: true, mode: 'terminal', target: p.target }),
    cloudDecide: async (p) => ({ ok: true, action: p.action, openUrl: p.action === 'manual' ? 'https://solo.trae.cn/task/123' : null }),
    listFiles: async () => [
      { id: 'f1', sessionId: 'trae:trae-enc-1', origin: 'trae-solo-cloud', remotePath: 'https://solo.trae.cn/task/123', localPath: '', status: 'need-choice', error: '等待用户选择处理方式' },
      { id: 'f2', sessionId: 'codebuddy:sess-a1', origin: 'workbuddy-cloud', remotePath: 'https://xxx.workbuddy.cn/doc/1', localPath: 'C:\\Users\\me\\AppData\\...\\cloud-files\\wb\\doc1.html', status: 'done', size: 10240 },
    ],
    settingsGet: async () => ({}),
    settingsSet: async () => ({ ok: true }),
    openExternal: async () => { },
    openPath: async () => { },
    providerStatus: async () => [
      { id: 'codebuddy', label: 'CodeBuddy / WorkBuddy', available: true },
      { id: 'trae', label: 'Trae / TRAE SOLO', available: true },
      { id: 'dsh', label: 'DeepSeek Harness', available: true },
      { id: 'opencode', label: 'OpenCode', available: false },
    ],
    onSessionsUpdated: () => { },
  };
  function mockList(f) {
    let list = sessions;
    if (f && f.provider) list = list.filter((s) => s.provider === f.provider);
    if (f && f.query) list = list.filter((s) => s.title.includes(f.query));
    return { sessions: list, providerStatus: [] };
  }
}

// ---- 视图切换 ----
document.querySelectorAll('.nav-btn').forEach((btn) => {
  btn.addEventListener('click', () => {
    document.querySelectorAll('.nav-btn').forEach((b) => b.classList.toggle('active', b === btn));
    document.querySelectorAll('.view').forEach((v) => v.classList.remove('active'));
    $('view-' + btn.dataset.view).classList.add('active');
    if (btn.dataset.view === 'cloud') renderFiles();
    if (btn.dataset.view === 'settings') loadSettings();
  });
});

function fmtTime(t) {
  if (!t) return '';
  const d = new Date(Number(t) || t);
  return `${d.getMonth() + 1}/${d.getDate()} ${String(d.getHours()).padStart(2, '0')}:${String(d.getMinutes()).padStart(2, '0')}`;
}

function switchView(name) {
  document.querySelectorAll('.view').forEach((v) => v.classList.toggle('active', v.id === 'view-' + name));
  if (name !== 'detail') state.current = null;
}

// ---- 会话列表 ----
async function refresh() {
  const data = await window.unify.listSessions({ provider: state.filter.provider || null });
  if (data && data.sessions) {
    state.sessions = data.sessions;
    state.providerStatus = data.providerStatus || [];
    renderSessions();
    renderProviderStatus();
  }
}
setInterval(() => { if (!$('view-detail').classList.contains('active')) refresh(); }, 10000);

function renderSessions() {
  const list = $('sessionList');
  const countEl = $('sessCount');
  if (countEl) countEl.textContent = state.sessions.length ? `${state.sessions.length} 个会话` : '';
  if (!state.sessions.length) { list.innerHTML = '<div class="empty">暂无会话。点击「刷新」扫描四个工具的本地数据。</div>'; return; }
  list.innerHTML = '';
  for (const s of state.sessions) {
    const el = document.createElement('div');
    el.className = 'session-item';
    el.innerHTML = `
      <div class="si-top">
        <span class="badge ${s.provider}">${PROVIDER_LABEL[s.provider] || s.provider}</span>
        ${s.cloudStatus && s.cloudStatus !== 'none' ? '<span class="badge cloud">云端</span>' : ''}
        ${s.projectKind === 'project'
          ? `<span class="pk">项目</span><span class="pk-val">${esc(s.projectName || '未命名项目')}</span>`
          : `<span class="pk">工作区</span><span class="pk-val">${esc(s.projectPath || '未知路径')}</span>`}
        <span class="si-time">${fmtTime(s.updatedAt)}</span>
      </div>
      <div class="session-title">${esc(s.title)}</div>
      <div class="session-meta">${s.messageCount || 0} 条消息</div>`;
    el.addEventListener('click', () => openDetail(s.id));
    list.appendChild(el);
  }
}

function renderProviderStatus() {
  const el = $('providerStatus');
  el.innerHTML = state.providerStatus.map((p) =>
    `<div class="${p.available ? 'p-ok' : 'p-missing'}">${p.available ? '●' : '○'} ${esc(p.label || p.id)}</div>`).join('');
}

$('searchBox').addEventListener('input', debounce(async (e) => {
  const q = e.target.value.trim();
  if (!q) { state.filter.query = ''; refresh(); return; }
  const results = await window.unify.search(q);
  state.sessions = results.map((r) => r.session);
  renderSessions();
}, 300));

$('filterProvider').addEventListener('change', (e) => { state.filter.provider = e.target.value; refresh(); });
$('btnRefresh').addEventListener('click', async () => { const d = await window.unify.scan(); state.sessions = d.sessions; state.providerStatus = d.providerStatus; renderSessions(); renderProviderStatus(); });
$('btnBack').addEventListener('click', () => { switchView('sessions'); refresh(); });

// ---- 会话详情 ----
// 调试：验证 pointer 事件是否到达 DOM（任何点击都短暂显示坐标横幅）

async function openDetail(id) {
  try {
    const data = await window.unify.getSession(id);
    if (!data) { showErr(`打开会话失败：后端未返回数据 (id=${id})`); return; }
    state.current = data;
    $('detailTitle').textContent = data.session.title;
    switchView('detail');
    renderTimeline(data.messages);
    renderCloudBanner(data);
  } catch (e) {
    showErr('打开会话出错：' + (e && e.message ? e.message : e));
  }
}

// 顶部错误横幅（自动消失），便于发现被静默吞掉的异常
function showErr(text) {
  let bar = document.getElementById('errBar');
  if (!bar) {
    bar = document.createElement('div');
    bar.id = 'errBar';
    bar.style.cssText = 'position:fixed;top:0;left:0;right:0;background:#b3261e;color:#fff;padding:10px 16px;font-size:13px;z-index:9999;box-shadow:0 2px 8px rgba(0,0,0,.4)';
    document.body.appendChild(bar);
  }
  bar.textContent = text;
  clearTimeout(bar._t);
  bar._t = setTimeout(() => bar.remove(), 6000);
}

window.addEventListener('unhandledrejection', (ev) => {
  showErr('未处理的异常：' + (ev.reason && ev.reason.message ? ev.reason.message : String(ev.reason)));
});
window.addEventListener('error', (ev) => { showErr('脚本错误：' + ev.message); });

function renderTimeline(messages) {
  const tl = $('timeline');
  if (!messages || !messages.length) { tl.innerHTML = '<div class="empty">无消息内容（可能需要 Trae 密钥或数据格式未识别）</div>'; return; }
  tl.innerHTML = '';
  for (const m of messages) {
    const el = document.createElement('div');
    el.className = 'msg ' + m.role;
    const roleLabel = m.role === 'user' ? '👤 用户' : m.role === 'assistant' ? '🤖 助手' : '🔧 工具';
    const toolBlocks = (m.blocks || []).filter((b) => b.type === 'tool_use')
      .map((b) => `<div class="tool-block">${esc(b.name)}(${esc(JSON.stringify(b.input || {}).slice(0, 120))}…)</div>`).join('');
    el.innerHTML = `<div class="msg-role">${roleLabel}${m.ts ? ' · ' + fmtTime(m.ts) : ''}</div>${toolBlocks}<div>${esc(m.text || '')}</div>`;
    tl.appendChild(el);
  }
}

function renderCloudBanner(data) {
  const el = $('cloudBanner');
  const files = data.files || [];
  const choice = files.find((f) => f.status === 'need-choice');
  const cloudFiles = files.filter((f) => f.status === 'done');
  if (choice) {
    el.innerHTML = `
      <div class="cloud-banner">
        <div class="cb-title">⚠️ 云端任务疑似因积分不足中断，部分文件可能尚未输出</div>
        <div class="hint">${esc(choice.error || '')}</div>
        <div class="cb-actions">
          <button class="btn primary" data-action="retry">🔄 重试下载</button>
          <button class="btn" data-action="partial">📦 下载已有部分</button>
          <button class="btn" data-action="manual">🌐 打开云端页面手动导出</button>
          <button class="btn ghost" data-action="ignore">忽略</button>
        </div>
      </div>`;
    el.querySelectorAll('[data-action]').forEach((b) => {
      b.addEventListener('click', async () => {
        const r = await window.unify.cloudDecide({ id: data.session.id, action: b.dataset.action });
        if (r && r.openUrl) window.unify.openExternal(r.openUrl);
        if (r && r.ok) { el.innerHTML = '<div class="cloud-banner ok"><div class="cb-title">✅ 已按你的选择处理</div></div>'; }
      });
    });
  } else if (data.session.cloudStatus === 'cloud' || cloudFiles.length) {
    el.innerHTML = `<div class="cloud-banner ok"><div class="cb-title">云端项目（已关联 ${cloudFiles.length} 个文件）</div></div>`;
  } else el.innerHTML = '';
}

// ---- 详情操作 ----
$('btnResume').addEventListener('click', async () => {
  if (!state.current) return;
  const r = await window.unify.resume(state.current.session.id);
  if (!r || !r.ok) alert('无法跳回原工具：' + ((r && r.error) || '未知错误'));
});
$('btnCopyCtx').addEventListener('click', async () => {
  if (!state.current) return;
  const r = await window.unify.copyContext(state.current.session.id);
  if (r && r.ok) log('已复制上下文到剪贴板（' + r.length + ' 字符），打开目标工具新会话粘贴即可。');
});
$('btnExport').addEventListener('click', async () => {
  if (!state.current) return;
  const r = await window.unify.exportMd(state.current.session.id);
  if (r && r.path) log('已导出：' + r.path);
});
$('btnInject').addEventListener('click', async () => {
  if (!state.current) return;
  const target = $('injectTarget').value;
  if (!target) { alert('请选择目标工具'); return; }
  const r = await window.unify.inject({ id: state.current.session.id, target, task: $('injectTask').value });
  if (r && r.ok) log(`已注入到 ${PROVIDER_LABEL[target]}（${r.mode === 'terminal' ? '新终端窗口' : r.mode}）。注意：上下文将发送给目标工具的模型服务。`);
  else alert('注入失败：' + ((r && r.error) || '未知错误'));
});

// ---- 云端文件页 ----
async function renderFiles() {
  const files = await window.unify.listFiles();
  const list = $('fileList');
  if (!files.length) { list.innerHTML = '<div class="empty">暂无云端文件记录。打开云端关联的会话即可触发下载/检测。</div>'; return; }
  list.innerHTML = '';
  for (const f of files) {
    const el = document.createElement('div');
    el.className = 'file-item';
    const statusText = { done: '✅ 已下载', failed: '❌ 失败', pending: '⏳ 等待', 'need-choice': '⚠️ 需要选择', 'resolved-ignore': '已忽略', 'resolved-manual': '手动导出', 'resolved-retry': '已重试', 'resolved-partial': '已下载部分' }[f.status] || f.status;
    el.innerHTML = `
      <span class="badge ${f.origin === 'choice' ? 'cloud' : ''}">${f.origin}</span>
      ${f.localPath ? `<a class="file-link" data-path="${esc(f.localPath)}">${esc(f.localPath)}</a>` : `<span class="file-link">${esc(f.remotePath || f.sessionId)}</span>`}
      <span class="status-${f.status}">${statusText}</span>
      ${f.error ? `<span class="hint">${esc(f.error)}</span>` : ''}`;
    const link = el.querySelector('.file-link[data-path]');
    if (link) link.addEventListener('click', () => window.unify.openPath(f.localPath));
    list.appendChild(el);
  }
}
$('btnCloudRefresh').addEventListener('click', renderFiles);

// ---- 设置 ----
async function loadSettings() {
  const s = await window.unify.settingsGet();
  $('setTraeKey').value = s.traeKey || '';
  $('setCmdCodebuddy').value = s.cmdCodebuddy || '';
  $('setCmdOpencode').value = s.cmdOpencode || '';
  $('setCmdDsh').value = s.cmdDsh || '';
  $('setWbCookie').value = s.workbuddyCookie || '';
}
$('btnSaveSettings').addEventListener('click', async () => {
  await window.unify.settingsSet({
    traeKey: $('setTraeKey').value,
    cmdCodebuddy: $('setCmdCodebuddy').value,
    cmdOpencode: $('setCmdOpencode').value,
    cmdDsh: $('setCmdDsh').value,
    workbuddyCookie: $('setWbCookie').value,
  });
  alert('已保存');
});

// ---- 工具函数 ----
function esc(s) { return String(s == null ? '' : s).replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c])); }
function debounce(fn, ms) { let t; return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); }; }
function log(line) {
  const el = $('migrateLog');
  el.textContent += `[${new Date().toLocaleTimeString()}] ${line}\n`;
}

refresh();
