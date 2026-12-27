(function () {
  'use strict';

  var Lib = window.KnowledgeLib;
  var Text = window.KnowledgeText;
  var Icons = window.KnowledgeIcons;
  var Theme = window.XgrassTheme || null;
  var lang = Theme ? Theme.initialLocale() : ((navigator.language || 'en').toLowerCase().indexOf('zh') === 0 ? 'zh' : 'en');
  var access = Lib.parseAccessHash(window.location.hash, "knowledgeAccess");
  var apiBase = Lib.hostCapabilityBase(window.location.pathname, "knowledge");
  var focusUrl = Lib.hostFocusPath(window.location.pathname);
  var MAX_ACTIVE_UPLOADS = 2;
  var fileMap = {};

  var state = {
    nav: { kind: 'all', id: null },
    scope: 'all',
    collections: [],
    docs: [], total: 0, hasMore: false, loaded: false, listLoading: false, listError: null, listSeq: 0,
    sortKey: 'time', sortDir: 'desc',
    selection: Lib.selectionEmpty(), activeId: null,
    bulk: { mode: null, busy: false, progress: '' },
    search: { query: '', active: false, status: 'idle', grouped: null, error: null, seq: 0, hit: null, timer: null },
    reader: { docId: null, detail: null, loading: false, error: null, outline: [], outlineTab: 'sections', page: 1, pageData: null, pageLoading: false, pageError: null, hl: '', panel: null, seq: 0, pageSeq: 0, opener: null },
    drawer: { open: false, draft: null, errors: [], saving: false, opener: null },
    uploads: [], uploadSeq: 0,
    tray: { visible: false, tab: 'uploads', collapsed: false },
    art: { items: [], loading: false, error: null, search: '', target: 'default', pendingId: null, pendingName: '', busyId: null, seq: 0 },
    palette: { open: false, query: '', index: 0, opener: null },
    help: { open: false, opener: null },
    expanded: ['group'], treeFocus: 'nav:all', renaming: null, renameError: '', delConfirm: null, newColl: { open: false, error: '' },
    pane: 'list', treeOpen: false, layout: 'full',
    conn: 'live', fails: 0, lastUpdated: 0, flashMsg: '', flashTimer: null, refreshTimer: null,
    indexingIds: [], failedIds: [], pendingReplace: null, pendingBoot: null,
    focusSeq: 0, focusStopped: false
  };

  /* ------------------------------------------------------------ helpers */

  function t(key, params) {
    var table = Text[lang] || Text.en;
    var text = table[key];
    if (text === undefined || text === null) text = Text.en[key];
    if (text === undefined || text === null) text = key;
    if (params) {
      Object.keys(params).forEach(function (name) {
        text = text.split('{' + name + '}').join(String(params[name]));
      });
    }
    return text;
  }

  function byId(id) { return document.getElementById(id); }
  function clear(node) { while (node && node.firstChild) node.removeChild(node.firstChild); return node; }
  function ic(name, size) { return Icons.make(name, size); }
  function idOf(doc) { return doc.id; }

  function el(tag, attrs, kids) {
    var node = document.createElement(tag);
    if (attrs) {
      Object.keys(attrs).forEach(function (key) {
        var v = attrs[key];
        if (v === undefined || v === null || v === false) return;
        if (key === 'text') node.textContent = String(v);
        else if (key === 'className') node.className = v;
        else if (key === 'value') node.value = String(v);
        else if (key === 'disabled' || key === 'hidden' || key === 'checked' || key === 'selected') node[key] = Boolean(v);
        else if (key.slice(0, 2) === 'on' && typeof v === 'function') node.addEventListener(key.slice(2).toLowerCase(), v);
        else node.setAttribute(key, v === true ? '' : String(v));
      });
    }
    (kids || []).forEach(function (child) {
      if (child === null || child === undefined) return;
      node.appendChild(typeof child === 'string' ? document.createTextNode(child) : child);
    });
    return node;
  }

  function btn(o) {
    var label = o.label || o.text || '';
    var node = el('button', {
      type: 'button', className: o.cls || 'kb-btn', 'aria-label': label || null, title: o.title || label || null,
      disabled: o.disabled, onClick: o.onClick, 'data-key': o.key || null, 'aria-pressed': o.pressed
    });
    if (o.icon) node.appendChild(ic(o.icon));
    if (o.text) node.appendChild(el('span', { className: o.icon ? 'kb-btn-text' : null, text: o.text }));
    return node;
  }

  function iconBtn(icon, label, onClick, key, disabled) {
    return btn({ cls: 'kb-icon-btn', icon: icon, label: label, onClick: onClick, key: key, disabled: disabled });
  }

  function stateBlock(kind, icon, title, hint, action) {
    var box = el('div', { className: 'kb-state', 'data-kind': kind, role: kind === 'error' ? 'alert' : null }, [
      el('span', { className: 'kb-state-mark' }, [ic(icon)]),
      el('div', { className: 'kb-state-title', text: title }),
      hint ? el('div', { className: 'kb-state-hint', text: hint }) : null
    ]);
    if (action) box.appendChild(btn({ text: action.label, icon: action.icon || 'refresh', onClick: action.run }));
    return box;
  }

  function skeleton(rows) {
    var box = el('div', { className: 'kb-skel', 'aria-hidden': 'true' });
    for (var i = 0; i < (rows || 8); i += 1) {
      box.appendChild(el('div', { className: 'kb-skel-row' }, [
        el('span', { className: 'kb-skel-box' }),
        el('div', null, [el('div', { className: 'kb-skel-line' }), el('div', { className: 'kb-skel-line short' })]),
        el('span', { className: 'kb-skel-line' })
      ]));
    }
    return box;
  }

  function keepFocus(container, fn) {
    var active = document.activeElement;
    var key = active && container.contains(active) ? active.getAttribute('data-key') : null;
    fn();
    if (key) focusKey(container, key);
  }

  function focusKey(container, key) {
    var nodes = container.querySelectorAll('[data-key]');
    for (var i = 0; i < nodes.length; i += 1) {
      if (nodes[i].getAttribute('data-key') === key) { nodes[i].focus(); return true; }
    }
    return false;
  }

  function trapTab(container, event) {
    if (event.key !== 'Tab') return;
    var nodes = container.querySelectorAll('button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), a[href], [tabindex="0"]');
    var list = Array.prototype.filter.call(nodes, function (n) { return n.offsetParent !== null || n === document.activeElement; });
    if (!list.length) { event.preventDefault(); return; }
    var first = list[0];
    var last = list[list.length - 1];
    if (event.shiftKey && document.activeElement === first) { event.preventDefault(); last.focus(); }
    else if (!event.shiftKey && document.activeElement === last) { event.preventDefault(); first.focus(); }
  }

  function announce(message) {
    var node = byId('kb-announce');
    node.textContent = '';
    window.setTimeout(function () { node.textContent = message || ''; }, 30);
  }

  function flash(message) {
    announce(message);
    state.flashMsg = message;
    renderFoot();
    window.clearTimeout(state.flashTimer);
    state.flashTimer = window.setTimeout(function () { state.flashMsg = ''; renderFoot(); }, 4000);
  }

  function collectionName(id) {
    for (var i = 0; i < state.collections.length; i += 1) {
      if (state.collections[i].id === id) return state.collections[i].name || id;
    }
    return '';
  }

  function collectionById(id) {
    for (var i = 0; i < state.collections.length; i += 1) {
      if (state.collections[i].id === id) return state.collections[i];
    }
    return null;
  }

  function navCollectionId() { return state.nav.kind === 'collection' ? state.nav.id : null; }
  function uploadTarget() { return navCollectionId() || 'default'; }
  function searchCollectionId() { return state.scope === 'here' ? navCollectionId() : null; }

  function statusCtx() {
    var indexing = state.indexingIds.slice();
    state.uploads.forEach(function (u) {
      if (u.replaceDocumentId && (u.state === 'uploading' || u.state === 'indexing')) indexing.push(u.replaceDocumentId);
    });
    return { indexingIds: indexing, failedIds: state.failedIds };
  }

  function listAdd(list, id) { if (list.indexOf(id) === -1) list.push(id); }
  function listDrop(list, id) { var at = list.indexOf(id); if (at !== -1) list.splice(at, 1); }

  /* ----------------------------------------------------------- transport */

  function setConn(next) {
    if (state.conn === next) return;
    var prev = state.conn;
    state.conn = next;
    renderConn();
    renderFoot();
    if (next === 'live' && prev !== 'live') refreshAll();
  }
  function noteOk() { state.fails = 0; setConn('live'); }
  function noteFail() { state.fails += 1; setConn(state.fails >= 3 ? 'stale' : 'retry'); }

  function api(method, path, body, query) {
    if (!access) return Promise.reject({ code: 'UNAUTHORIZED', status: 401, message: t('noAccess') });
    var options = { method: method, headers: { 'x-knowledge-access': access }, cache: 'no-store' };
    if (method !== 'GET' && body !== undefined) {
      options.headers['content-type'] = 'application/json';
      options.body = JSON.stringify(body);
    }
    return fetch(apiBase + path + Lib.buildQuery(query || {}), options).then(function (response) {
      noteOk();
      return response.text().then(function (text) {
        var data = null;
        try { data = text ? JSON.parse(text) : null; } catch (error) { data = null; }
        if (!response.ok) {
          throw {
            status: response.status,
            code: (data && data.code) || 'HTTP_' + response.status,
            message: (data && data.message) || response.statusText || 'Request failed'
          };
        }
        return data;
      });
    }, function (error) {
      noteFail();
      throw { code: 'network', message: (error && error.message) || 'network' };
    });
  }

  function humanError(error) { return t('err_' + Lib.classifyError(error)); }

  /* -------------------------------------------------- static labels/layout */

  function applyStatic() {
    document.title = t('title');
    Array.prototype.forEach.call(document.querySelectorAll('[data-i18n]'), function (n) { n.textContent = t(n.getAttribute('data-i18n')); });
    Array.prototype.forEach.call(document.querySelectorAll('[data-i18n-label]'), function (n) {
      var label = t(n.getAttribute('data-i18n-label'));
      n.setAttribute('aria-label', label);
      if (n.tagName === 'BUTTON') n.setAttribute('title', label);
    });
    Array.prototype.forEach.call(document.querySelectorAll('[data-i18n-placeholder]'), function (n) { n.setAttribute('placeholder', t(n.getAttribute('data-i18n-placeholder'))); });
    byId('kb-import').setAttribute('aria-label', t('import'));
    byId('kb-import').setAttribute('title', t('import'));
    updateScopeUi();
  }

  function updateScopeUi() {
    var here = byId('kb-scope-here');
    var all = byId('kb-scope-all');
    var inColl = Boolean(navCollectionId());
    here.disabled = !inColl;
    here.setAttribute('aria-pressed', String(inColl && state.scope === 'here'));
    all.setAttribute('aria-pressed', String(!inColl || state.scope === 'all'));
    var input = byId('kb-search');
    input.setAttribute('placeholder', inColl && state.scope === 'here' ? t('searchPlaceholderHere', { name: collectionName(navCollectionId()) }) : t('searchPlaceholder'));
  }

  function applyLayout() {
    var mode = Lib.layoutMode(window.innerWidth);
    state.layout = mode;
    var app = byId('kb-app');
    app.setAttribute('data-layout', mode);
    app.setAttribute('data-pane', state.pane);
    app.setAttribute('data-tree', state.treeOpen ? 'open' : 'closed');
    var toggle = byId('kb-nav-toggle');
    toggle.hidden = mode === 'full';
    toggle.setAttribute('aria-expanded', String(mode === 'two' ? state.treeOpen : state.pane === 'tree'));
    byId('kb-back').hidden = !(mode === 'stack' && state.pane !== 'list');
  }

  function setPane(pane) { state.pane = pane; applyLayout(); }

  /* ----------------------------------------------------------- collections */

  function loadCollections() {
    return api('GET', '/collections').then(function (data) {
      state.collections = (data && data.collections) || [];
      state.collError = false;
      if (state.nav.kind === 'collection' && !collectionById(state.nav.id)) {
        state.nav = { kind: 'all', id: null };
        state.scope = 'all';
        loadList(false);
      }
      if (!collectionById(state.art.target)) state.art.target = 'default';
      updateScopeUi();
      renderTree();
      renderFoot();
      renderListHead();
      renderTrayBody();
    }).catch(function () { state.collError = true; renderTree(); renderFoot(); });
  }

  function treeRows() {
    var rows = [{ id: 'nav:all', parentId: null, kind: 'all' }, { id: 'nav:recent', parentId: null, kind: 'recent' }, { id: 'group', parentId: null, kind: 'group' }];
    state.collections.forEach(function (c) { rows.push({ id: 'c:' + c.id, parentId: 'group', kind: 'collection', collection: c }); });
    return rows;
  }

  function isNavSelected(row) {
    if (row.kind === 'all') return state.nav.kind === 'all';
    if (row.kind === 'recent') return state.nav.kind === 'recent';
    if (row.kind === 'collection') return state.nav.kind === 'collection' && state.nav.id === row.collection.id;
    return false;
  }

  function totalDocs() {
    var sum = 0;
    state.collections.forEach(function (c) { sum += Number(c.documentCount) || 0; });
    return sum;
  }

  function treeItem(row) {
    var coll = row.collection;
    var selected = isNavSelected(row);
    var renaming = coll && state.renaming === coll.id;
    var name = row.kind === 'all' ? t('navAll') : row.kind === 'recent' ? t('navRecent') : row.kind === 'group' ? t('navCollections') : (coll.name || coll.id);
    var item = el('div', {
      className: 'kb-tree-item', role: 'treeitem', 'data-key': row.id, 'data-coll': coll ? coll.id : null,
      tabindex: state.treeFocus === row.id ? '0' : '-1',
      'aria-level': row.parentId ? '2' : '1',
      'aria-selected': row.kind === 'group' ? null : String(selected),
      'aria-expanded': row.kind === 'group' ? String(state.expanded.indexOf('group') !== -1) : null
    });
    item.style.setProperty('--lvl', row.parentId ? '1' : '0');
    var iconName = row.kind === 'all' ? 'layers' : row.kind === 'recent' ? 'clock' : row.kind === 'group' ? 'chevronRight' : 'folder';
    var icon = ic(iconName);
    if (row.kind === 'group') icon.setAttribute('class', 'kb-svg kb-tree-chev');
    item.appendChild(el('span', { className: 'kb-tree-icon', 'aria-hidden': 'true' }, [icon]));
    if (renaming) {
      var input = el('input', { className: 'kb-input kb-tree-rename', type: 'text', value: coll.name, maxlength: '80', 'aria-label': t('renameLabel', { name: coll.name }), 'aria-invalid': state.renameError ? 'true' : null });
      input.addEventListener('keydown', function (event) {
        if (event.key === 'Enter') { event.preventDefault(); commitRename(coll, input.value); }
        else if (event.key === 'Escape') { event.preventDefault(); event.stopPropagation(); cancelRename(); }
      });
      input.addEventListener('blur', function () { window.setTimeout(function () { if (state.renaming === coll.id) cancelRename(); }, 120); });
      item.appendChild(input);
    } else {
      item.appendChild(el('span', { className: 'kb-tree-name', text: name }));
      if (!coll) item.setAttribute('aria-label', name + (row.kind === 'all' ? ', ' + totalDocs() : ''));
      if (row.kind === 'all') item.appendChild(el('span', { className: 'kb-tree-count', text: String(totalDocs()) }));
      if (coll) {
        if (coll.isDefault) item.appendChild(el('span', { className: 'kb-tree-count', text: t('defaultBadge') }));
        item.appendChild(el('span', { className: 'kb-tree-count', text: String(coll.documentCount || 0) }));
        var actions = el('span', { className: 'kb-tree-actions' }, [
          iconBtn('edit', t('renameLabel', { name: coll.name }), function (e) { e.stopPropagation(); startRename(coll); }),
          coll.isDefault ? null : iconBtn('trash', t('collDeleteTitle', { name: coll.name }), function (e) { e.stopPropagation(); requestDelete(coll); })
        ]);
        actions.querySelectorAll('button').forEach(function (b) { b.setAttribute('tabindex', '-1'); });
        item.appendChild(actions);
        item.setAttribute('aria-label', name + ', ' + (coll.documentCount || 0));
        item.setAttribute('draggable', 'false');
        item.addEventListener('dragover', function (e) {
          if (Array.prototype.indexOf.call((e.dataTransfer && e.dataTransfer.types) || [], Lib.DOC_DRAG_TYPE) === -1) return;
          e.preventDefault();
          item.setAttribute('data-drop', 'over');
        });
        item.addEventListener('dragleave', function () { item.removeAttribute('data-drop'); });
        item.addEventListener('drop', function (e) {
          item.removeAttribute('data-drop');
          var raw = e.dataTransfer && e.dataTransfer.getData(Lib.DOC_DRAG_TYPE);
          if (!raw) return;
          e.preventDefault();
          e.stopPropagation();
          moveDocs(Lib.decodeDragDocs(raw), coll.id);
        });
      }
    }
    item.addEventListener('click', function (e) {
      if (e.target.closest && (e.target.closest('.kb-tree-actions') || e.target.tagName === 'INPUT')) return;
      state.treeFocus = row.id;
      activateTreeItem(row.id);
    });
    return item;
  }

  function renderTree() {
    var tree = byId('kb-tree');
    keepFocus(tree, function () {
      clear(tree);
      Lib.treeVisibleRows(treeRows(), state.expanded).forEach(function (row) {
        tree.appendChild(treeItem(row));
        if (row.kind === 'collection' && state.renaming === row.collection.id && state.renameError) {
          tree.appendChild(el('div', { className: 'kb-field-error', role: 'alert' }, [ic('alert', 14), state.renameError]));
        }
        if (row.kind === 'collection' && state.delConfirm && state.delConfirm.id === row.collection.id) tree.appendChild(deleteConfirmBlock(row.collection));
      });
      if (state.collError) {
        tree.appendChild(el('div', { className: 'kb-field-error', role: 'alert', style: 'padding: 6px 8px; flex-wrap: wrap;' }, [ic('alert', 14), t('errorTitle'), btn({ cls: 'kb-btn kb-btn-quiet', text: t('retry'), icon: 'refresh', key: 'coll-retry', onClick: loadCollections })]));
      }
    });
    if (state.renaming) {
      var input = tree.querySelector('.kb-tree-rename');
      if (input && document.activeElement !== input) { input.focus(); input.select(); }
    }
    renderNewSlot();
  }

  function activateTreeItem(id) {
    if (id === 'group') {
      if (state.expanded.indexOf('group') === -1) state.expanded.push('group'); else listDrop(state.expanded, 'group');
      renderTree();
    } else if (id === 'nav:all') selectNav({ kind: 'all', id: null });
    else if (id === 'nav:recent') selectNav({ kind: 'recent', id: null });
    else if (id.indexOf('c:') === 0) selectNav({ kind: 'collection', id: id.slice(2) });
  }

  function onTreeKey(event) {
    var item = event.target.closest && event.target.closest('.kb-tree-item');
    if (!item || event.target.tagName === 'INPUT') return;
    var id = item.getAttribute('data-key');
    var key = event.key;
    var coll = id.indexOf('c:') === 0 ? collectionById(id.slice(2)) : null;
    if (key === 'Enter' || key === ' ') { event.preventDefault(); state.treeFocus = id; activateTreeItem(id); return; }
    if (key === 'F2' && coll) { event.preventDefault(); startRename(coll); return; }
    if (key === 'Delete' && coll && !coll.isDefault) { event.preventDefault(); requestDelete(coll); return; }
    if (['ArrowUp', 'ArrowDown', 'ArrowLeft', 'ArrowRight', 'Home', 'End'].indexOf(key) === -1) return;
    event.preventDefault();
    var res = Lib.treeKey(treeRows(), state.expanded, id, key);
    state.expanded = res.expanded;
    state.treeFocus = res.focusId || id;
    renderTree();
    focusKey(byId('kb-tree'), state.treeFocus);
  }

  function startRename(coll) {
    state.renaming = coll.id;
    state.renameError = '';
    state.delConfirm = null;
    renderTree();
  }
  function cancelRename() {
    var id = state.renaming;
    state.renaming = null;
    state.renameError = '';
    renderTree();
    if (id) focusKey(byId('kb-tree'), 'c:' + id);
  }
  function validateName(name) {
    if (!name) return t('nameRequired');
    if (name.length > 80) return t('nameTooLong');
    return '';
  }
  function commitRename(coll, raw) {
    var name = String(raw || '').trim();
    var problem = validateName(name);
    if (problem) { state.renameError = problem; renderTree(); return; }
    if (name === coll.name) { cancelRename(); return; }
    api('PATCH', '/collections/' + encodeURIComponent(coll.id), { name: name }).then(function () {
      state.renaming = null;
      state.renameError = '';
      flash(t('collRenamed'));
      return loadCollections();
    }).then(function () { focusKey(byId('kb-tree'), 'c:' + coll.id); })
      .catch(function (error) { state.renameError = humanError(error) === t('err_unknown') ? Lib.errorMessage(error) : humanError(error); renderTree(); });
  }

  function requestDelete(coll) {
    if (coll.isDefault) return;
    state.renaming = null;
    state.delConfirm = { id: coll.id, loading: true, impact: null, error: '' };
    renderTree();
    api('GET', '/collections/' + encodeURIComponent(coll.id) + '/impact').then(function (impact) {
      if (!state.delConfirm || state.delConfirm.id !== coll.id) return;
      state.delConfirm.loading = false;
      state.delConfirm.impact = impact;
      renderTree();
      focusKey(byId('kb-tree'), 'del-cancel');
    }).catch(function (error) {
      if (!state.delConfirm || state.delConfirm.id !== coll.id) return;
      state.delConfirm.loading = false;
      state.delConfirm.error = Lib.errorMessage(error);
      renderTree();
    });
  }

  function closeDelete() {
    var id = state.delConfirm && state.delConfirm.id;
    state.delConfirm = null;
    renderTree();
    if (id) focusKey(byId('kb-tree'), 'c:' + id);
  }

  function deleteConfirmBlock(coll) {
    var c = state.delConfirm;
    var box = el('div', { className: 'kb-confirm', role: 'group', 'aria-label': t('collDeleteTitle', { name: coll.name }) }, [
      el('div', { className: 'kb-confirm-title', text: t('collDeleteTitle', { name: coll.name }) })
    ]);
    var impact = c.impact;
    var count = Number((impact && impact.documentCount) || 0);
    var target = (impact && impact.defaultTargetId) || 'default';
    if (c.loading) box.appendChild(el('div', { className: 'kb-muted', text: t('collDeleteChecking') }));
    else if (c.error) box.appendChild(el('div', { className: 'kb-field-error', role: 'alert' }, [ic('alert', 14), c.error]));
    else if (count === 0) box.appendChild(el('div', { text: t('collDeleteEmpty') }));
    else {
      box.appendChild(el('div', { text: t('collDeleteImpact', { count: count, target: collectionName(target) || target }) }));
      var list = el('ul');
      ((impact && impact.documents) || []).slice(0, 8).forEach(function (doc) { list.appendChild(el('li', { text: doc.name || doc.id })); });
      if (count > 8) list.appendChild(el('li', { text: t('collDeleteMore', { count: count - 8 }) }));
      box.appendChild(list);
    }
    var actions = el('div', { className: 'kb-confirm-actions' }, [
      btn({ text: t('cancel'), key: 'del-cancel', onClick: closeDelete })
    ]);
    if (!c.loading && !c.error) {
      actions.insertBefore(btn({ cls: 'kb-btn kb-btn-solid-danger', text: count ? t('collDeleteConfirm') : t('delete'), key: 'del-yes', onClick: function () { confirmDelete(coll, target); } }), actions.firstChild);
    }
    if (c.error) actions.appendChild(btn({ text: t('retry'), icon: 'refresh', onClick: function () { requestDelete(coll); } }));
    box.appendChild(actions);
    return box;
  }

  function confirmDelete(coll, target) {
    api('DELETE', '/collections/' + encodeURIComponent(coll.id), { confirm: true, moveTo: target }).then(function (result) {
      state.delConfirm = null;
      flash(t('collDeleted', { count: (result && result.movedDocuments) || 0 }));
      if (state.nav.kind === 'collection' && state.nav.id === coll.id) selectNav({ kind: 'all', id: null });
      else scheduleRefresh();
      return loadCollections();
    }).catch(function (error) {
      state.delConfirm.error = Lib.errorMessage(error);
      renderTree();
    });
  }

  function renderNewSlot() {
    var slot = byId('kb-new-collection-slot');
    keepFocus(slot, function () {
      clear(slot);
      if (!state.newColl.open) {
        slot.appendChild(btn({ cls: 'kb-btn kb-btn-quiet', icon: 'plus', text: t('newCollection'), key: 'new-open', onClick: openNewCollection }));
        return;
      }
      var input = el('input', { className: 'kb-input', type: 'text', maxlength: '80', id: 'kb-new-name', 'data-key': 'new-input', placeholder: t('newCollectionPlaceholder'), 'aria-label': t('newCollection'), 'aria-invalid': state.newColl.error ? 'true' : null, 'aria-describedby': state.newColl.error ? 'kb-new-error' : null });
      input.addEventListener('keydown', function (e) {
        if (e.key === 'Enter') { e.preventDefault(); submitNewCollection(input.value); }
        else if (e.key === 'Escape') { e.preventDefault(); e.stopPropagation(); closeNewCollection(); }
      });
      slot.appendChild(input);
      if (state.newColl.error) slot.appendChild(el('div', { className: 'kb-field-error', id: 'kb-new-error', role: 'alert' }, [ic('alert', 14), state.newColl.error]));
      slot.appendChild(el('div', { className: 'kb-confirm-actions' }, [
        btn({ cls: 'kb-btn kb-btn-primary', text: t('create'), onClick: function () { submitNewCollection(input.value); } }),
        btn({ text: t('cancel'), onClick: closeNewCollection })
      ]));
    });
  }
  function openNewCollection() {
    state.newColl = { open: true, error: '' };
    renderNewSlot();
    byId('kb-new-name').focus();
  }
  function closeNewCollection() {
    state.newColl = { open: false, error: '' };
    renderNewSlot();
    focusKey(byId('kb-new-collection-slot'), 'new-open');
  }
  function submitNewCollection(raw) {
    var name = String(raw || '').trim();
    var problem = validateName(name);
    if (problem) { state.newColl.error = problem; renderNewSlot(); byId('kb-new-name').focus(); return; }
    api('POST', '/collections', { name: name }).then(function (created) {
      state.newColl = { open: false, error: '' };
      flash(t('collCreated'));
      return loadCollections().then(function () {
        if (created && created.id) selectNav({ kind: 'collection', id: created.id });
      });
    }).catch(function (error) {
      state.newColl.error = error && error.code === 'already_exists' ? t('err_exists') : Lib.errorMessage(error);
      renderNewSlot();
      byId('kb-new-name').focus();
    });
  }

  function selectNav(nav) {
    state.nav = nav;
    state.scope = nav.kind === 'collection' ? 'here' : 'all';
    state.treeFocus = nav.kind === 'collection' ? 'c:' + nav.id : 'nav:' + nav.kind;
    state.selection = Lib.selectionEmpty();
    state.bulk.mode = null;
    state.docs = [];
    state.loaded = false;
    state.hasMore = false;
    state.total = 0;
    state.treeOpen = false;
    if (state.layout === 'stack') state.pane = 'list';
    applyLayout();
    updateScopeUi();
    renderTree();
    renderListHead();
    if (state.search.active) runSearch();
    loadList(false);
  }

  /* ------------------------------------------------------------- doc list */

  function visibleDocs() {
    if (state.nav.kind === 'recent') return Lib.sortDocuments(state.docs, 'time', 'desc');
    return Lib.sortDocuments(state.docs, state.sortKey, state.sortDir);
  }

  function loadList(append) {
    var seq = state.listSeq + 1;
    state.listSeq = seq;
    state.listLoading = true;
    state.listError = null;
    renderList();
    var q = { offset: append ? state.docs.length : 0, limit: state.nav.kind === 'recent' ? 20 : 50 };
    var cid = navCollectionId();
    if (cid) q.collectionId = cid;
    return api('GET', '/documents', undefined, q).then(function (data) {
      if (seq !== state.listSeq) return;
      var docs = (data && data.documents) || [];
      state.docs = append ? state.docs.concat(docs) : docs;
      state.total = Number(data && data.total) || 0;
      state.hasMore = state.nav.kind !== 'recent' && Boolean(data && data.has_more);
      if (state.nav.kind === 'recent') state.total = state.docs.length;
      state.listLoading = false;
      state.loaded = true;
      state.lastUpdated = Date.now();
      state.selection = Lib.selectionPrune(state.selection, state.docs.map(idOf));
      if (state.activeId && !state.docs.some(function (d) { return d.id === state.activeId; })) state.activeId = null;
      renderListHead();
      renderList();
      renderFoot();
    }).catch(function (error) {
      if (seq !== state.listSeq) return;
      state.listLoading = false;
      state.listError = error;
      renderList();
    });
  }

  function renderListHead() {
    var title = state.nav.kind === 'all' ? t('titleAll') : state.nav.kind === 'recent' ? t('titleRecent') : (collectionName(state.nav.id) || t('titleAll'));
    byId('kb-list-title').textContent = title;
    var count = state.hasMore ? t('listCountOf', { loaded: state.docs.length, total: state.total }) : t('listCount', { count: state.total });
    byId('kb-list-count').textContent = state.loaded ? count : '';
    var select = byId('kb-sort');
    select.parentNode.hidden = state.nav.kind === 'recent';
    clear(select);
    [['time:desc', 'sortTimeDesc'], ['name:asc', 'sortNameAsc'], ['pages:desc', 'sortPagesDesc'], ['type:asc', 'sortTypeAsc']].forEach(function (pair) {
      select.appendChild(el('option', { value: pair[0], text: t(pair[1]), selected: pair[0] === state.sortKey + ':' + state.sortDir }));
    });
    select.value = state.sortKey + ':' + state.sortDir;
  }

  function statusBadge(status) {
    var icon = status === 'ready' ? 'checkCircle' : status === 'indexing' ? 'sync' : 'alert';
    var label = status === 'ready' ? t('statusReady') : status === 'indexing' ? t('statusIndexing') : t('statusFailed');
    return el('span', { className: 'kb-badge', 'data-status': status }, [ic(icon), label]);
  }

  function docRow(doc) {
    var id = doc.id;
    var status = Lib.documentStatus(doc, statusCtx());
    var statusText = status === 'ready' ? t('statusReady') : status === 'indexing' ? t('statusIndexing') : t('statusFailed');
    var selected = Lib.selectionHas(state.selection, id);
    var typeLabel = Lib.fileTypeLabel(doc.name);
    var row = el('div', {
      className: 'kb-row', role: 'option', 'data-key': id, 'data-id': id, draggable: 'true',
      tabindex: id === state.activeId ? '0' : '-1',
      'aria-selected': String(selected),
      'aria-current': state.reader.docId === id ? 'true' : null,
      'aria-label': t('rowLabel', { name: doc.name || id, type: typeLabel, pages: doc.page_count || 0, status: statusText, time: Lib.formatRelative(doc.created_at, lang) })
    });
    var check = el('span', { className: 'kb-check', 'aria-hidden': 'true' }, [ic('check')]);
    var sub = el('div', { className: 'kb-row-sub' }, [
      el('span', { text: typeLabel }),
      el('span', { text: t('pagesCount', { count: doc.page_count || 0 }) }),
      el('span', { text: Lib.formatRelative(doc.created_at, lang) })
    ]);
    if (state.nav.kind !== 'collection' && doc.collectionId && collectionName(doc.collectionId)) {
      sub.appendChild(el('span', { text: t('inCollection', { name: collectionName(doc.collectionId) }) }));
    }
    row.appendChild(check);
    row.appendChild(el('div', { className: 'kb-row-main' }, [el('div', { className: 'kb-row-title', text: doc.name || id }), sub]));
    row.appendChild(el('div', { className: 'kb-row-side' }, [statusBadge(status)]));
    row.addEventListener('click', function (e) { onRowClick(e, id); });
    row.addEventListener('dragstart', function (e) {
      var ids = Lib.selectionHas(state.selection, id) ? state.selection.ids : [id];
      e.dataTransfer.setData(Lib.DOC_DRAG_TYPE, Lib.encodeDragDocs(ids));
      e.dataTransfer.effectAllowed = 'move';
      row.setAttribute('data-dragging', 'true');
    });
    row.addEventListener('dragend', function () { row.removeAttribute('data-dragging'); });
    return row;
  }

  function renderList() {
    renderBulk();
    var body = byId('kb-list-body');
    keepFocus(body, function () {
      clear(body);
      if (state.search.active) { renderResults(body); return; }
      if (!access) { body.appendChild(stateBlock('error', 'alert', t('errorTitle'), t('noAccess'))); return; }
      if (state.listError && !state.docs.length) {
        body.appendChild(stateBlock('error', 'alert', t('errorTitle'), t('errorHint') + ' ' + humanError(state.listError), { label: t('retry'), run: function () { loadCollections(); loadList(false); } }));
        return;
      }
      if (state.listLoading && !state.docs.length) { body.appendChild(skeleton(8)); return; }
      var docs = visibleDocs();
      if (!docs.length) {
        if (state.nav.kind === 'collection') body.appendChild(stateBlock('empty', 'folder', t('emptyCollectionTitle'), t('emptyCollectionHint'), { label: t('import'), icon: 'upload', run: openImportPicker }));
        else body.appendChild(stateBlock('empty', 'package', t('emptyLibraryTitle'), t('emptyLibraryHint'), { label: t('import'), icon: 'upload', run: openImportPicker }));
        return;
      }
      if (!state.activeId || !docs.some(function (d) { return d.id === state.activeId; })) state.activeId = docs[0].id;
      var list = el('div', { className: 'kb-list', role: 'listbox', 'aria-multiselectable': 'true', 'aria-label': t('listLabel') });
      docs.forEach(function (doc) { list.appendChild(docRow(doc)); });
      list.addEventListener('keydown', onListKey);
      body.appendChild(list);
      if (state.listError) {
        body.appendChild(el('div', { className: 'kb-field-error', role: 'alert' }, [ic('alert', 14), humanError(state.listError), btn({ cls: 'kb-btn kb-btn-quiet', text: t('retry'), icon: 'refresh', onClick: function () { loadList(false); } })]));
      }
      if (state.hasMore) {
        body.appendChild(el('div', { className: 'kb-more' }, [btn({ text: state.listLoading ? t('loadingMore') : t('loadMore'), disabled: state.listLoading, key: 'more', onClick: function () { loadList(true); } })]));
      }
    });
  }

  function focusRow(id) {
    var list = byId('kb-list-body');
    Array.prototype.forEach.call(list.querySelectorAll('.kb-row'), function (row) {
      row.setAttribute('tabindex', row.getAttribute('data-id') === id ? '0' : '-1');
    });
    focusKey(list, id);
  }

  function onRowClick(event, id) {
    var order = visibleDocs().map(idOf);
    state.activeId = id;
    if (event.target.closest && event.target.closest('.kb-check')) {
      state.selection = Lib.selectionToggle(state.selection, id);
    } else if (event.shiftKey || event.ctrlKey || event.metaKey) {
      var openId = state.reader.docId;
      if (!state.selection.ids.length && openId && openId !== id && order.indexOf(openId) !== -1) {
        state.selection = Lib.selectionSet(state.selection, openId);
      }
      state.selection = Lib.selectionClick(state.selection, order, id, { shift: event.shiftKey, ctrl: event.ctrlKey, meta: event.metaKey });
    } else {
      if (state.selection.ids.length) state.selection = Lib.selectionEmpty();
      renderList();
      openDoc(id, 1, { focus: false });
      return;
    }
    renderList();
  }

  function onListKey(event) {
    var row = event.target.closest && event.target.closest('.kb-row');
    if (!row) return;
    var id = row.getAttribute('data-id');
    var order = visibleDocs().map(idOf);
    var at = order.indexOf(id);
    var key = event.key;
    if ((event.ctrlKey || event.metaKey) && key.toLowerCase() === 'a') {
      event.preventDefault();
      state.selection = Lib.selectionAll(order);
      renderList();
      return;
    }
    if (key === ' ') {
      event.preventDefault();
      state.selection = Lib.selectionToggle(state.selection, id);
      renderList();
      return;
    }
    if (key === 'Enter') { event.preventDefault(); state.activeId = id; renderList(); openDoc(id, 1, { focus: true }); return; }
    if (key === 'Delete') {
      event.preventDefault();
      if (!state.selection.ids.length) state.selection = Lib.selectionSet(state.selection, id);
      state.bulk.mode = 'delete';
      renderList();
      focusKey(byId('kb-bulk'), 'bulk-cancel');
      return;
    }
    var next = Lib.rovingIndex(at, order.length, key);
    if (next === -1) return;
    event.preventDefault();
    var nid = order[next];
    state.activeId = nid;
    if (event.shiftKey && (key === 'ArrowDown' || key === 'ArrowUp')) {
      var base = state.selection.anchor ? state.selection : Lib.selectionSet(state.selection, id);
      state.selection = Lib.selectionRange(base, order, nid);
      renderList();
    }
    focusRow(nid);
  }

  /* --------------------------------------------------------- bulk actions */

  function runBatch(ids, work, onProgress) {
    var results = [];
    var chain = Promise.resolve();
    ids.forEach(function (id) {
      chain = chain.then(function () {
        return work(id).then(function () { results.push({ id: id, ok: true }); }, function (error) { results.push({ id: id, ok: false, error: error }); }).then(function () { if (onProgress) onProgress(results.length, ids.length); });
      });
    });
    return chain.then(function () { return results; });
  }

  function finishBatch(results, okMessage) {
    var summary = Lib.summarizeBatch(results);
    state.selection = Lib.selectionPrune({ ids: summary.failedIds, anchor: null }, state.docs.map(idOf));
    state.bulk.mode = null;
    state.bulk.busy = false;
    state.bulk.progress = '';
    flash(summary.failed ? t('bulkPartial', { ok: summary.ok, failed: summary.failed }) : okMessage || t('bulkDone', { ok: summary.ok }));
    scheduleRefresh();
    renderList();
    return summary;
  }

  function batchProgress(done, total) {
    state.bulk.progress = t('bulkProgress', { done: done, total: total });
    renderBulk();
  }

  function moveDocs(ids, collectionId) {
    if (!ids.length) return Promise.resolve();
    state.bulk.busy = true;
    return runBatch(ids, function (id) { return api('POST', '/documents/' + encodeURIComponent(id) + '/move', { collectionId: collectionId }); }, batchProgress).then(function (results) {
      var summary = finishBatch(results, t('moved', { count: ids.length, name: collectionName(collectionId) }));
      if (state.reader.docId && ids.indexOf(state.reader.docId) !== -1) openDoc(state.reader.docId, state.reader.page, { reload: true });
      return summary;
    });
  }

  function reindexDocs(ids) {
    state.bulk.busy = true;
    ids.forEach(function (id) { listAdd(state.indexingIds, id); listDrop(state.failedIds, id); });
    renderList();
    return runBatch(ids, function (id) { return api('POST', '/documents/' + encodeURIComponent(id) + '/reindex', {}); }, batchProgress).then(function (results) {
      results.forEach(function (r) { listDrop(state.indexingIds, r.id); if (!r.ok) listAdd(state.failedIds, r.id); });
      return finishBatch(results, t('reindexed'));
    });
  }

  function deleteDocs(ids) {
    state.bulk.busy = true;
    return runBatch(ids, function (id) { return api('DELETE', '/documents/' + encodeURIComponent(id)); }, batchProgress).then(function (results) {
      var gone = results.filter(function (r) { return r.ok; }).map(idOf);
      state.docs = state.docs.filter(function (d) { return gone.indexOf(d.id) === -1; });
      if (state.reader.docId && gone.indexOf(state.reader.docId) !== -1) closeReader(false);
      return finishBatch(results, t('deleted'));
    });
  }

  function renderBulk() {
    var box = byId('kb-bulk');
    var ids = state.selection.ids;
    if (!ids.length || state.search.active) { box.hidden = true; clear(box); return; }
    box.hidden = false;
    var order = visibleDocs().map(idOf);
    var tri = Lib.selectionState(state.selection, order);
    var busy = state.bulk.busy;
    keepFocus(box, function () {
      clear(box);
      var master = el('button', { type: 'button', className: 'kb-check', role: 'checkbox', 'aria-checked': tri === 'all' ? 'true' : tri === 'some' ? 'mixed' : 'false', 'aria-label': t('selectAll'), 'data-state': tri, 'data-key': 'bulk-all', disabled: busy, onClick: function () { state.selection = Lib.selectionToggleAll(state.selection, order); renderList(); } }, [ic(tri === 'some' ? 'more' : 'check')]);
      box.appendChild(master);
      box.appendChild(el('span', { className: 'kb-bulk-count', text: busy && state.bulk.progress ? state.bulk.progress : t('selectedCount', { count: ids.length }) }));
      box.appendChild(btn({ icon: 'move', text: t('bulkMove'), key: 'bulk-move', disabled: busy, pressed: String(state.bulk.mode === 'move'), onClick: function () { state.bulk.mode = state.bulk.mode === 'move' ? null : 'move'; renderBulk(); } }));
      box.appendChild(btn({ icon: 'sync', text: t('bulkReindex'), key: 'bulk-reindex', disabled: busy, onClick: function () { reindexDocs(ids.slice()); } }));
      box.appendChild(btn({ cls: 'kb-btn kb-btn-danger', icon: 'trash', text: t('bulkDelete'), key: 'bulk-delete', disabled: busy, onClick: function () { state.bulk.mode = 'delete'; renderBulk(); focusKey(box, 'bulk-cancel'); } }));
      box.appendChild(iconBtn('close', t('clearSelection'), function () { state.selection = Lib.selectionEmpty(); state.bulk.mode = null; renderList(); }, 'bulk-clear', busy));
      if (state.bulk.mode === 'move' && !busy) {
        var select = el('select', { className: 'kb-select', 'aria-label': t('bulkMoveTarget'), 'data-key': 'bulk-target' });
        state.collections.forEach(function (c) { select.appendChild(el('option', { value: c.id, text: c.name, selected: c.id === navCollectionId() ? null : null })); });
        box.appendChild(el('div', { className: 'kb-bulk-confirm' }, [
          select,
          btn({ cls: 'kb-btn kb-btn-primary', text: t('bulkMoveApply'), onClick: function () { moveDocs(ids.slice(), select.value); } }),
          btn({ text: t('cancel'), key: 'bulk-cancel', onClick: function () { state.bulk.mode = null; renderBulk(); } })
        ]));
      } else if (state.bulk.mode === 'delete' && !busy) {
        box.appendChild(el('div', { className: 'kb-bulk-confirm', role: 'alert' }, [
          el('span', { text: t('bulkDeleteConfirm', { count: ids.length }) }),
          btn({ cls: 'kb-btn kb-btn-solid-danger', text: t('bulkDeleteYes'), onClick: function () { deleteDocs(ids.slice()); } }),
          btn({ text: t('cancel'), key: 'bulk-cancel', onClick: function () { state.bulk.mode = null; renderBulk(); } })
        ]));
      }
    });
  }

  /* ---------------------------------------------------------------- search */

  function runSearch() {
    var input = byId('kb-search');
    var q = input.value.trim();
    byId('kb-search-clear').hidden = !input.value;
    window.clearTimeout(state.search.timer);
    if (!q) { exitSearch(false); return; }
    var seq = state.search.seq + 1;
    state.search.seq = seq;
    state.search.query = q;
    state.search.active = true;
    state.search.status = 'loading';
    state.search.error = null;
    renderList();
    var body = { mode: 'keyword', query: q, limit: 30 };
    var cid = searchCollectionId();
    if (cid) body.collectionId = cid;
    api('POST', '/search', body).then(function (data) {
      if (seq !== state.search.seq) return;
      state.search.grouped = Lib.groupSearchResults(data, collectionName);
      state.search.status = 'ok';
      announce(t('searchSummary', { docs: state.search.grouped.groups.length, hits: state.search.grouped.hitCount }));
      renderList();
    }).catch(function (error) {
      if (seq !== state.search.seq) return;
      state.search.status = 'error';
      state.search.error = error;
      announce(t('searchFailed'));
      renderList();
    });
  }

  function exitSearch(clearInput) {
    window.clearTimeout(state.search.timer);
    state.search.seq += 1;
    state.search.active = false;
    state.search.query = '';
    state.search.status = 'idle';
    state.search.grouped = null;
    state.search.hit = null;
    if (clearInput) byId('kb-search').value = '';
    byId('kb-search-clear').hidden = true;
    renderList();
  }

  function markedText(text, query, className) {
    var node = el('span', { className: className || null });
    Lib.splitByRanges(text, Lib.highlightRanges(text, query)).forEach(function (part) {
      node.appendChild(part.hit ? el('mark', { className: 'kb-mark', text: part.text }) : document.createTextNode(part.text));
    });
    return node;
  }

  function renderResults(body) {
    var s = state.search;
    var scopeText = searchCollectionId() ? t('searchScopeHere', { name: collectionName(searchCollectionId()) }) : t('searchScopeAllLabel');
    var head = el('div', { className: 'kb-results-head' }, [
      el('span', { className: 'kb-results-title', text: t('searchResultsTitle', { query: s.query }) }),
      el('span', { className: 'kb-muted', text: scopeText }),
      el('span', { className: 'kb-grow' }),
      btn({ cls: 'kb-btn kb-btn-quiet', icon: 'close', text: t('exitSearch'), onClick: function () { exitSearch(true); focusRowSoon(); } })
    ]);
    var wrap = el('div', { className: 'kb-results' }, [head]);
    body.appendChild(wrap);
    if (s.status === 'loading') { wrap.appendChild(el('div', { className: 'kb-muted', role: 'status', text: t('searching') })); wrap.appendChild(skeleton(4)); return; }
    if (s.status === 'error') { wrap.appendChild(stateBlock('error', 'alert', t('searchFailed'), humanError(s.error), { label: t('retry'), run: runSearch })); return; }
    var grouped = s.grouped || { groups: [], hitCount: 0 };
    if (!grouped.groups.length) { wrap.appendChild(stateBlock('empty', 'search', t('emptySearchTitle', { query: s.query }), t('emptySearchHint'))); return; }
    head.insertBefore(el('span', { className: 'kb-muted', text: t('searchSummary', { docs: grouped.groups.length, hits: grouped.hitCount }) }), head.children[2]);
    var hitButtons = [];
    grouped.groups.forEach(function (group) {
      var box = el('div', { className: 'kb-result-group' }, [
        el('div', { className: 'kb-result-head' }, [
          ic('file'),
          el('span', { className: 'kb-result-name', text: group.name }),
          group.collectionName ? el('span', { className: 'kb-badge', text: group.collectionName }) : null
        ])
      ]);
      if (!group.matches.length) {
        box.appendChild(btn({ cls: 'kb-hit', text: group.name, onClick: function () { openDoc(group.docId, 1, { hl: s.query, focus: true }); } }));
      }
      group.matches.forEach(function (match) {
        var current = s.hit && s.hit.docId === group.docId && s.hit.page === match.page;
        var hit = el('button', { type: 'button', className: 'kb-hit', 'data-key': 'hit:' + group.docId + ':' + match.page, 'aria-current': current ? 'true' : null, tabindex: '-1', 'aria-label': group.name + ', ' + t('hitPage', { page: match.page }) + ', ' + match.snippet });
        hit.appendChild(el('span', { className: 'kb-hit-page', text: t('hitPage', { page: match.page }) }));
        hit.appendChild(markedText(match.snippet, s.query, 'kb-hit-text'));
        hit.addEventListener('click', function () { s.hit = { docId: group.docId, page: match.page }; openDoc(group.docId, match.page, { hl: s.query, focus: true }); renderList(); });
        hitButtons.push(hit);
        box.appendChild(hit);
      });
      wrap.appendChild(box);
    });
    if (hitButtons.length) hitButtons[0].setAttribute('tabindex', '0');
    wrap.addEventListener('keydown', function (event) {
      var at = hitButtons.indexOf(document.activeElement);
      var next = Lib.rovingIndex(at, hitButtons.length, event.key);
      if (at === -1 || next === -1) return;
      event.preventDefault();
      hitButtons.forEach(function (h, i) { h.setAttribute('tabindex', i === next ? '0' : '-1'); });
      hitButtons[next].focus();
    });
  }

  function focusRowSoon() {
    window.setTimeout(function () { if (state.activeId) focusRow(state.activeId); }, 0);
  }

  /* ----------------------------------------------------------------- reader */

  function isIndexing(id) { return statusCtx().indexingIds.indexOf(id) !== -1; }

  function openDoc(id, page, opts) {
    if (!Lib.validateDocumentId(id)) return Promise.resolve();
    var o = opts || {};
    var r = state.reader;
    var seq = r.seq + 1;
    r.seq = seq;
    var same = r.docId === id && r.detail && !o.reload;
    if (r.docId !== id) { r.detail = null; r.outline = []; r.pageData = null; r.panel = null; r.error = null; r.opener = document.activeElement && document.activeElement.getAttribute ? document.activeElement.getAttribute('data-key') : null; }
    r.docId = id;
    r.hl = o.hl || '';
    r.page = Math.max(1, Number(page) || 1);
    r.loading = !same;
    state.activeId = id;
    if (state.layout === 'stack') state.pane = 'reader';
    applyLayout();
    renderReader();
    syncCurrent();
    if (same) return loadPage(Lib.clampPage(r.page, r.detail.page_count), o.focus);
    return Promise.all([
      api('GET', '/documents/' + encodeURIComponent(id)),
      api('GET', '/documents/' + encodeURIComponent(id) + '/structure').catch(function () { return null; })
    ]).then(function (res) {
      if (seq !== r.seq) return;
      r.detail = res[0];
      r.outline = Lib.flattenOutline(res[1] && res[1].structure);
      r.outlineTab = r.outline.length > 1 ? 'sections' : 'pages';
      r.loading = false;
      r.error = null;
      r.page = Lib.clampPage(r.page, r.detail.page_count);
      renderReader();
      return loadPage(r.page, o.focus);
    }).catch(function (error) {
      if (seq !== r.seq) return;
      r.loading = false;
      r.error = error;
      renderReader();
    });
  }

  function syncCurrent() {
    Array.prototype.forEach.call(byId('kb-list-body').querySelectorAll('.kb-row'), function (row) {
      if (row.getAttribute('data-id') === state.reader.docId) row.setAttribute('aria-current', 'true'); else row.removeAttribute('aria-current');
    });
  }

  function loadPage(n, focusAfter) {
    var r = state.reader;
    if (!r.docId) return Promise.resolve();
    var seq = r.pageSeq + 1;
    r.pageSeq = seq;
    r.page = n;
    r.pageLoading = true;
    r.pageError = null;
    renderReader();
    return api('GET', '/documents/' + encodeURIComponent(r.docId) + '/pages', undefined, { pages: String(n) }).then(function (data) {
      if (seq !== r.pageSeq) return;
      r.pageData = (data && data.content && data.content[0]) || { page: n, text: '' };
      r.pageLoading = false;
      renderReader();
      var area = byId('kb-reader').querySelector('.kb-pages');
      if (area) {
        var mark = area.querySelector('.kb-mark');
        if (mark && mark.scrollIntoView) mark.scrollIntoView({ block: 'center' });
        if (focusAfter) area.focus({ preventScroll: true });
      }
    }).catch(function (error) {
      if (seq !== r.seq && seq !== r.pageSeq) return;
      r.pageLoading = false;
      r.pageError = error;
      renderReader();
    });
  }

  function goPage(n) {
    var r = state.reader;
    if (!r.detail) return;
    var next = Lib.clampPage(n, r.detail.page_count);
    if (next === r.page && r.pageData) return;
    loadPage(next, false);
  }

  function closeReader(restoreFocus) {
    var r = state.reader;
    var opener = r.opener;
    r.seq += 1;
    r.docId = null;
    r.detail = null;
    r.panel = null;
    r.hl = '';
    state.drawer.open = false;
    if (state.layout === 'stack') state.pane = 'list';
    applyLayout();
    renderReader();
    renderDrawer();
    syncCurrent();
    if (restoreFocus !== false) {
      if (!(opener && focusKey(byId('kb-list-body'), opener))) focusRowSoon();
    }
  }

  function currentOutlineIndex(r) {
    var best = -1;
    var level = -1;
    r.outline.forEach(function (n, i) { if (r.page >= n.start && r.page <= n.end && n.level >= level) { best = i; level = n.level; } });
    return best;
  }

  function renderReader() {
    var host = byId('kb-reader');
    var r = state.reader;
    keepFocus(host, function () {
      clear(host);
      if (!r.docId) { host.appendChild(stateBlock('empty', 'file', t('readerEmptyTitle'), t('readerEmptyHint'))); return; }
      if (r.error && !r.detail) { host.appendChild(stateBlock('error', 'alert', t('docLoadFailed'), humanError(r.error), { label: t('retry'), run: function () { openDoc(r.docId, r.page, { reload: true }); } })); return; }
      if (r.loading || !r.detail) { host.appendChild(skeleton(6)); return; }
      var d = r.detail;
      var total = Number(d.page_count) || 1;
      var indexing = isIndexing(d.id);
      var status = Lib.documentStatus(d, statusCtx());
      host.appendChild(el('div', { className: 'kb-reader-head' }, [
        el('h2', { className: 'kb-reader-title', text: d.name || d.id, title: d.name || d.id }),
        statusBadge(status),
        el('div', { className: 'kb-reader-actions' }, [
          btn({ icon: 'edit', text: t('docEdit'), key: 'act-edit', onClick: openDrawer }),
          btn({ icon: 'move', text: t('docMove'), key: 'act-move', pressed: String(r.panel === 'move'), onClick: function () { r.panel = r.panel === 'move' ? null : 'move'; renderReader(); } }),
          btn({ icon: 'replace', text: t('docReplace'), key: 'act-replace', onClick: function () { state.pendingReplace = d.id; byId('kb-file-input').click(); } }),
          btn({ icon: 'sync', text: t('docReindex'), key: 'act-reindex', disabled: indexing || d.managedAvailable === false, onClick: function () { reindexDocs([d.id]).then(function () { openDoc(d.id, r.page, { reload: true }); }); } }),
          btn({ cls: 'kb-btn kb-btn-danger', icon: 'trash', text: t('docDelete'), key: 'act-delete', pressed: String(r.panel === 'delete'), onClick: function () { r.panel = r.panel === 'delete' ? null : 'delete'; renderReader(); focusKey(host, 'panel-cancel'); } }),
          iconBtn('close', t('shReaderClose'), function () { closeReader(true); }, 'act-close')
        ])
      ]));
      if (r.panel === 'move') {
        var select = el('select', { className: 'kb-select', 'aria-label': t('bulkMoveTarget'), 'data-key': 'panel-target' });
        state.collections.forEach(function (c) { if (c.id !== d.collectionId) select.appendChild(el('option', { value: c.id, text: c.name })); });
        host.appendChild(el('div', { className: 'kb-confirm' }, [el('div', { className: 'kb-confirm-actions' }, [
          select,
          btn({ cls: 'kb-btn kb-btn-primary', text: t('bulkMoveApply'), disabled: !select.options.length, onClick: function () { var target = select.value; r.panel = null; moveDocs([d.id], target); } }),
          btn({ text: t('cancel'), key: 'panel-cancel', onClick: function () { r.panel = null; renderReader(); } })
        ])]));
      } else if (r.panel === 'delete') {
        host.appendChild(el('div', { className: 'kb-confirm', role: 'alert' }, [
          el('div', { text: t('docDeleteConfirm', { name: d.name || d.id }) }),
          el('div', { className: 'kb-confirm-actions' }, [
            btn({ cls: 'kb-btn kb-btn-solid-danger', text: t('docDeleteYes'), onClick: function () { r.panel = null; deleteDocs([d.id]); } }),
            btn({ text: t('cancel'), key: 'panel-cancel', onClick: function () { r.panel = null; renderReader(); } })
          ])
        ]));
      }
      if (d.managedAvailable === false) host.appendChild(el('div', { className: 'kb-reader-notice', role: 'status' }, [ic('info'), el('span', { text: t('docNoSource') })]));
      var body = el('div', { className: 'kb-reader-body' });
      body.appendChild(outlineBlock(r, total));
      body.appendChild(pageBlock(r, total));
      host.appendChild(body);
    });
  }

  function outlineBlock(r, total) {
    var box = el('div', { className: 'kb-outline' });
    var tabs = el('div', { className: 'kb-outline-tabs', role: 'tablist', 'aria-label': t('outline') });
    [['sections', 'outlineSections'], ['pages', 'outlinePages']].forEach(function (pair) {
      tabs.appendChild(el('button', { type: 'button', className: 'kb-outline-tab', role: 'tab', 'data-key': 'tab:' + pair[0], 'aria-selected': String(r.outlineTab === pair[0]), text: t(pair[1]), onClick: function () { r.outlineTab = pair[0]; renderReader(); } }));
    });
    box.appendChild(tabs);
    if (r.outlineTab === 'sections') {
      var list = el('div', { className: 'kb-outline-list' });
      if (!r.outline.length) list.appendChild(el('div', { className: 'kb-muted', style: 'padding: 8px', text: t('outlineNone') }));
      var cur = currentOutlineIndex(r);
      r.outline.forEach(function (n, i) {
        var item = el('button', { type: 'button', className: 'kb-outline-item', 'data-key': 'o:' + i, 'aria-current': i === cur ? 'true' : null, 'aria-label': n.title + ', ' + t('pageGo', { page: n.start }), onClick: function () { goPage(n.start); } }, [
          el('span', { text: n.title }),
          el('span', { className: 'kb-outline-range', text: n.start === n.end ? String(n.start) : n.start + '-' + n.end })
        ]);
        item.style.setProperty('--lvl', String(Math.min(n.level, 4)));
        list.appendChild(item);
      });
      box.appendChild(list);
    } else {
      var grid = el('div', { className: 'kb-pages-grid' });
      Lib.pageNumbers(total).forEach(function (p) {
        grid.appendChild(el('button', { type: 'button', className: 'kb-pagebtn', 'data-key': 'p:' + p, 'aria-current': p === r.page ? 'true' : null, 'aria-label': t('pageGo', { page: p }), text: String(p), onClick: function () { goPage(p); } }));
      });
      box.appendChild(grid);
    }
    return box;
  }

  function pageBlock(r, total) {
    var wrap = el('div', { className: 'kb-pagepane' });
    wrap.appendChild(el('div', { className: 'kb-pagebar' }, [
      iconBtn('back', t('prevPage'), function () { goPage(r.page - 1); }, 'prev', r.page <= 1),
      el('span', { className: 'kb-pagebar-label', text: t('pageOf', { page: r.page, total: total }) }),
      iconBtn('chevronRight', t('nextPage'), function () { goPage(r.page + 1); }, 'next', r.page >= total)
    ]));
    var area = el('div', { className: 'kb-pages', tabindex: '-1', role: 'region', 'aria-label': t('pageOf', { page: r.page, total: total }), 'aria-busy': r.pageLoading ? 'true' : null });
    if (r.pageError) {
      area.appendChild(stateBlock('error', 'alert', t('pageLoadFailed'), humanError(r.pageError), { label: t('retry'), run: function () { loadPage(r.page, false); } }));
    } else if (r.pageLoading && !r.pageData) {
      area.appendChild(skeleton(5));
    } else if (r.pageData) {
      var p = r.pageData;
      var text = p.text || '';
      var path = Array.isArray(p.titlePath) ? p.titlePath.filter(Boolean).join(' › ') : '';
      var ranges = Lib.highlightRanges(text, r.hl);
      var para = el('p', { className: 'kb-page-text' });
      if (!text.trim()) para.textContent = t('pageEmpty');
      else Lib.splitByRanges(text, ranges).forEach(function (part) { para.appendChild(part.hit ? el('mark', { className: 'kb-mark', text: part.text }) : document.createTextNode(part.text)); });
      area.appendChild(el('article', { className: 'kb-page-card', 'aria-current': ranges.length ? 'true' : null }, [
        el('div', { className: 'kb-page-head' }, [el('strong', { text: t('pageOf', { page: r.page, total: total }) }), path ? el('span', { text: t('pageTitlePath', { path: path }) }) : null]),
        para
      ]));
    }
    wrap.appendChild(area);
    return wrap;
  }

  /* ----------------------------------------------------------------- drawer */

  function openDrawer() {
    var d = state.reader.detail;
    if (!d) return;
    state.drawer = { open: true, draft: { name: d.name || '', description: d.description === 'No description provided' ? '' : (d.description || ''), metadata: JSON.stringify(d.metadata || {}, null, 2) }, errors: [], saving: false, opener: document.activeElement };
    renderDrawer();
    byId('kb-f-name').focus();
  }

  function closeDrawer() {
    var opener = state.drawer.opener;
    state.drawer.open = false;
    renderDrawer();
    if (opener && document.body.contains(opener)) opener.focus(); else focusKey(byId('kb-reader'), 'act-edit');
  }

  function renderDrawer() {
    var drawer = byId('kb-drawer');
    var scrim = byId('kb-drawer-scrim');
    var dr = state.drawer;
    var d = state.reader.detail;
    var open = dr.open && d;
    drawer.hidden = !open;
    scrim.hidden = !open;
    clear(drawer);
    if (!open) return;
    drawer.appendChild(el('div', { className: 'kb-drawer-head' }, [el('h2', { className: 'kb-drawer-title', id: 'kb-drawer-title', text: t('drawerTitle') }), iconBtn('close', t('close'), closeDrawer)]));
    var body = el('div', { className: 'kb-drawer-body' });
    if (dr.errors.length) {
      var list = el('ul');
      dr.errors.forEach(function (err) {
        var link = el('a', { href: '#', text: err.msg, onClick: function (e) { e.preventDefault(); var f = err.field && byId('kb-f-' + err.field); if (f) f.focus(); } });
        list.appendChild(el('li', null, [link]));
      });
      body.appendChild(el('div', { className: 'kb-errsum', id: 'kb-errsum', tabindex: '-1', role: 'alert' }, [el('div', { className: 'kb-errsum-title' }, [ic('alert'), t('errorSummary', { count: dr.errors.length })]), list]));
    }
    var dl = el('dl', { className: 'kb-dl' });
    function row(k, v) { dl.appendChild(el('dt', { text: k })); dl.appendChild(el('dd', { text: v })); }
    row(t('fieldCollection'), collectionName(d.collectionId) || d.collectionId || '');
    row(t('fieldPages'), String(d.page_count || 0));
    row(t('fieldCreated'), Lib.formatTime(d.created_at));
    row(t('fieldManaged'), d.managedAvailable ? t('managedYes') : t('managedNo'));
    if (d.source) row(t('fieldSource'), d.source);
    if (d.sourceArtifactId) row(t('fieldArtifact'), d.sourceArtifactId);
    body.appendChild(dl);
    function errFor(field) { return dr.errors.filter(function (e) { return e.field === field; })[0]; }
    function field(name, labelKey, control) {
      var err = errFor(name);
      control.id = 'kb-f-' + name;
      if (err) { control.setAttribute('aria-invalid', 'true'); control.setAttribute('aria-describedby', 'kb-e-' + name); }
      return el('div', { className: 'kb-field' }, [
        el('label', { for: 'kb-f-' + name, text: t(labelKey) }), control,
        err ? el('div', { className: 'kb-field-error', id: 'kb-e-' + name }, [ic('alert', 14), err.msg]) : null
      ]);
    }
    var nameIn = el('input', { className: 'kb-input', type: 'text', value: dr.draft.name, maxlength: '200' });
    var descIn = el('input', { className: 'kb-input', type: 'text', value: dr.draft.description });
    var metaIn = el('textarea', { className: 'kb-textarea', rows: '6', spellcheck: 'false', value: dr.draft.metadata });
    nameIn.addEventListener('input', function () { dr.draft.name = nameIn.value; });
    descIn.addEventListener('input', function () { dr.draft.description = descIn.value; });
    metaIn.addEventListener('input', function () { dr.draft.metadata = metaIn.value; });
    body.appendChild(field('name', 'fieldName', nameIn));
    body.appendChild(field('description', 'fieldDescription', descIn));
    body.appendChild(field('metadata', 'fieldMetadata', metaIn));
    drawer.appendChild(body);
    drawer.appendChild(el('div', { className: 'kb-drawer-foot' }, [
      btn({ text: t('cancel'), onClick: closeDrawer }),
      btn({ cls: 'kb-btn kb-btn-primary', text: t('save'), disabled: dr.saving, onClick: saveDrawer })
    ]));
  }

  function saveDrawer() {
    var dr = state.drawer;
    var d = state.reader.detail;
    var errors = [];
    var name = dr.draft.name.trim();
    if (!name) errors.push({ field: 'name', msg: t('nameRequired') });
    var metadata = {};
    try {
      metadata = JSON.parse(dr.draft.metadata.trim() || '{}');
      if (!metadata || typeof metadata !== 'object' || Array.isArray(metadata)) throw new Error('shape');
    } catch (error) { errors.push({ field: 'metadata', msg: t('metaInvalid') }); }
    if (errors.length) { dr.errors = errors; renderDrawer(); var s = byId('kb-errsum'); if (s) s.focus(); return; }
    dr.saving = true;
    dr.errors = [];
    renderDrawer();
    api('PATCH', '/documents/' + encodeURIComponent(d.id), { name: name, description: dr.draft.description.trim(), metadata: metadata }).then(function () {
      dr.saving = false;
      closeDrawer();
      flash(t('saved'));
      openDoc(d.id, state.reader.page, { reload: true });
      scheduleRefresh();
    }).catch(function (error) {
      dr.saving = false;
      dr.errors = [{ field: null, msg: humanError(error) === t('err_unknown') ? Lib.errorMessage(error) : humanError(error) }];
      renderDrawer();
      var summaryNode = byId('kb-errsum');
      if (summaryNode) summaryNode.focus();
    });
  }

  /* ------------------------------------------------- connection, footer */

  function renderConn() {
    var live = byId('kb-live');
    var label = state.conn === 'live' ? t('connLive') : state.conn === 'retry' ? t('connRetry') : t('connStale');
    live.setAttribute('data-state', state.conn);
    live.setAttribute('aria-label', label);
    live.setAttribute('title', label);
    var bar = byId('kb-offline');
    bar.hidden = state.conn === 'live';
    bar.setAttribute('data-level', state.conn);
    bar.textContent = state.conn === 'stale' ? t('offlineStale') : state.conn === 'retry' ? t('offlineRetry') : '';
  }

  function renderFoot() {
    var label = state.conn === 'live' ? t('connLive') : state.conn === 'retry' ? t('connRetry') : t('connStale');
    byId('kb-foot-conn').textContent = label;
    byId('kb-foot-count').textContent = state.loaded ? t('footCount', { docs: totalDocs(), collections: state.collections.length }) : '';
    var updated = state.lastUpdated ? t('footUpdated', { time: Lib.formatRelative(new Date(state.lastUpdated).toISOString(), lang) }) : '';
    byId('kb-foot-time').textContent = state.flashMsg || updated;
  }

  function scheduleRefresh() {
    window.clearTimeout(state.refreshTimer);
    state.refreshTimer = window.setTimeout(function () {
      loadCollections();
      if (!state.search.active) loadList(false);
    }, 350);
  }

  function refreshAll() {
    loadCollections();
    loadList(false);
    if (state.search.active) runSearch();
    if (state.reader.docId && (state.layout !== 'stack' || state.pane === 'reader')) {
      openDoc(state.reader.docId, state.reader.page, { reload: true });
    }
  }

  /* --------------------------------------------------------------- uploads */

  function base64FromArrayBuffer(buffer) {
    var bytes = new Uint8Array(buffer);
    var binary = '';
    var step = 0x8000;
    for (var i = 0; i < bytes.length; i += step) {
      binary += String.fromCharCode.apply(null, bytes.subarray(i, i + step));
    }
    return btoa(binary);
  }

  function openImportPicker() {
    state.pendingReplace = null;
    byId('kb-file-input').click();
  }

  function uploadIndex(id) {
    for (var i = 0; i < state.uploads.length; i += 1) {
      if (state.uploads[i].id === id) return i;
    }
    return -1;
  }

  function uploadRunning(id) {
    var at = uploadIndex(id);
    return at !== -1 && (state.uploads[at].state === 'uploading' || state.uploads[at].state === 'indexing');
  }

  function stepUpload(id, event) {
    var at = uploadIndex(id);
    if (at === -1) return null;
    var next = Lib.uploadStep(state.uploads[at], event);
    state.uploads[at] = next;
    trayChanged();
    return next;
  }

  function cancelRemote(uploadId) {
    if (!uploadId) return;
    api('DELETE', '/uploads/' + encodeURIComponent(uploadId)).catch(function () { /* already gone */ });
  }

  function addFiles(fileList, opts) {
    var o = opts || {};
    var files = Array.prototype.slice.call(fileList || []);
    if (o.replaceDocumentId) files = files.slice(0, 1);
    if (!files.length) return;
    var target = o.collectionId || uploadTarget();
    files.forEach(function (file) {
      var item = Lib.createUploadItem(++state.uploadSeq, { name: file.name, size: file.size, collectionId: target, replaceDocumentId: o.replaceDocumentId || null });
      var bad = '';
      if (!Lib.isSupportedFile(file.name)) bad = 'unsupported';
      else if (!file.size) bad = 'empty';
      if (bad) {
        item = Lib.uploadStep(item, { type: 'fail', code: bad, message: t('err_' + Lib.classifyError({ code: bad })) });
      } else {
        fileMap[item.id] = file;
      }
      state.uploads.push(item);
    });
    state.tray.visible = true;
    state.tray.tab = 'uploads';
    state.tray.collapsed = false;
    renderTray();
    pumpUploads();
  }

  function pumpUploads() {
    Lib.nextToStart(state.uploads, MAX_ACTIVE_UPLOADS).forEach(function (id) { startUpload(id); });
  }

  function failUpload(id, error, uploadId) {
    if (uploadId) cancelRemote(uploadId);
    var at = uploadIndex(id);
    var name = at === -1 ? '' : state.uploads[at].name;
    stepUpload(id, { type: 'fail', code: (error && error.code) || '', message: humanError(error) });
    announce(t('uploadAnnounceFailed', { name: name }));
  }

  function startUpload(id) {
    var at = uploadIndex(id);
    if (at === -1) return Promise.resolve();
    var item0 = state.uploads[at];
    var file = fileMap[id];
    stepUpload(id, { type: 'start' });
    if (!file) {
      failUpload(id, { code: 'not_found' }, null);
      return Promise.resolve();
    }
    var plan = Lib.planChunks(item0.size);
    var chunkSize = plan.chunkSize;
    var uploadId = null;
    var body = { name: item0.name, size: item0.size, chunks: plan.chunks };
    if (item0.collectionId) body.collectionId = item0.collectionId;
    if (item0.replaceDocumentId) body.replaceDocumentId = item0.replaceDocumentId;
    return api('POST', '/uploads', body).then(function (created) {
      uploadId = created.uploadId;
      chunkSize = created.chunkSize || plan.chunkSize;
      if (!uploadRunning(id)) { cancelRemote(uploadId); throw { code: 'cancelled' }; }
      stepUpload(id, { type: 'created', uploadId: uploadId, chunks: plan.chunks });
      var sequence = Promise.resolve();
      for (var i = 0; i < plan.chunks; i += 1) {
        (function (index) {
          sequence = sequence.then(function () {
            if (!uploadRunning(id)) throw { code: 'cancelled' };
            var start = index * chunkSize;
            var blob = file.slice(start, Math.min(item0.size, start + chunkSize));
            return blob.arrayBuffer().then(function (buffer) {
              return api('PUT', '/uploads/' + encodeURIComponent(uploadId) + '/chunks/' + index, { data: base64FromArrayBuffer(buffer) });
            }).then(function () { stepUpload(id, { type: 'chunk', index: index }); });
          });
        })(i);
      }
      return sequence;
    }).then(function () {
      if (!uploadRunning(id)) throw { code: 'cancelled' };
      stepUpload(id, { type: 'indexing' });
      return api('POST', '/uploads/' + encodeURIComponent(uploadId) + '/complete', {});
    }).then(function (result) {
      scheduleRefresh();
      if (!uploadRunning(id)) return;
      stepUpload(id, { type: 'done' });
      delete fileMap[id];
      var name = (result && result.name) || item0.name;
      if (item0.replaceDocumentId) {
        listDrop(state.failedIds, item0.replaceDocumentId);
        flash(t('replaced'));
        if (state.reader.docId === item0.replaceDocumentId) openDoc(item0.replaceDocumentId, state.reader.page, { reload: true });
      } else {
        flash(t('uploadAnnounceDone', { name: name }));
      }
    }).catch(function (error) {
      if (error && error.code === 'cancelled') return;
      failUpload(id, error, uploadId);
    }).then(pumpUploads);
  }

  function cancelUpload(id) {
    var at = uploadIndex(id);
    if (at === -1) return;
    var item = state.uploads[at];
    if (item.uploadId && uploadRunning(id)) cancelRemote(item.uploadId);
    stepUpload(id, { type: 'cancel' });
    delete fileMap[id];
    pumpUploads();
  }

  function retryUpload(id) {
    var at = uploadIndex(id);
    if (at === -1) return;
    if (!fileMap[id]) { removeUpload(id); return; }
    stepUpload(id, { type: 'retry' });
    pumpUploads();
  }

  function removeUpload(id) {
    if (uploadRunning(id)) cancelUpload(id);
    state.uploads = state.uploads.filter(function (u) { return u.id !== id; });
    delete fileMap[id];
    renderTray();
  }

  function clearFinished() {
    state.uploads = state.uploads.filter(function (u) { return u.state !== 'done' && u.state !== 'cancelled'; });
    renderTray();
  }

  /* ------------------------------------------------------------------ tray */

  function traySummaryText() {
    var s = Lib.uploadQueueSummary(state.uploads);
    if (!s.total) return '';
    var parts = [t('traySummary', { done: s.done, total: s.total })];
    if (s.active + s.queued) parts.push(t('trayActive', { count: s.active + s.queued }));
    if (s.failed) parts.push(t('trayFailed', { count: s.failed }));
    return parts.join(' · ');
  }

  function updateTraySummary() {
    var node = byId('kb-tray-summary');
    if (node) node.textContent = traySummaryText();
  }

  function trayChanged() {
    if (state.tray.visible && state.tray.tab === 'uploads') renderTray();
    else updateTraySummary();
  }

  function renderTrayBody() { renderTray(); }

  function uploadStatusText(item) {
    if (item.state === 'done') return t('uploadDone');
    if (item.state === 'error') return item.error || t('uploadFailed');
    if (item.state === 'cancelled') return t('uploadCancelled');
    if (item.state === 'indexing') return t('uploadIndexing');
    if (item.state === 'uploading') return t('uploadUploading', { percent: Math.round((item.progress || 0) * 100) });
    return t('uploadQueued');
  }

  function uploadRow(item) {
    var row = el('div', { className: 'kb-up', role: 'listitem', 'data-state': item.state });
    row.appendChild(el('div', { className: 'kb-up-name', text: item.name, title: item.name }));
    var status = el('div', { className: 'kb-up-status' }, [
      item.state === 'error' ? ic('alert', 14) : item.state === 'done' ? ic('checkCircle', 14) : null,
      uploadStatusText(item),
      item.collectionId && collectionName(item.collectionId) ? el('span', { className: 'kb-muted', text: '· ' + t('uploadTo', { name: collectionName(item.collectionId) }) }) : null
    ]);
    row.appendChild(status);
    var bar = el('div', { className: 'kb-progress', role: 'progressbar', 'aria-valuemin': '0', 'aria-valuemax': '100', 'aria-valuenow': String(Math.round((item.progress || 0) * 100)), 'aria-label': item.name });
    var fill = el('div', { className: 'kb-progress-fill' });
    fill.style.setProperty('--p', String(item.state === 'error' ? 1 : item.progress || 0));
    bar.appendChild(fill);
    row.appendChild(bar);
    var actions = el('div', { className: 'kb-up-actions' });
    if (item.state === 'queued' || item.state === 'uploading' || item.state === 'indexing') {
      actions.appendChild(iconBtn('stop', t('uploadCancel', { name: item.name }), function () { cancelUpload(item.id); }, 'up-cancel-' + item.id));
    }
    if (item.state === 'error' || item.state === 'cancelled') {
      actions.appendChild(iconBtn('refresh', t('uploadRetry', { name: item.name }), function () { retryUpload(item.id); }, 'up-retry-' + item.id));
    }
    if (item.state === 'done' || item.state === 'error' || item.state === 'cancelled') {
      actions.appendChild(iconBtn('close', t('uploadRemove', { name: item.name }), function () { removeUpload(item.id); }, 'up-remove-' + item.id));
    }
    row.appendChild(actions);
    return row;
  }

  function renderTray() {
    var tray = byId('kb-tray');
    tray.hidden = !state.tray.visible;
    if (!state.tray.visible) { clear(tray); return; }
    tray.setAttribute('data-collapsed', String(state.tray.collapsed));
    var summary = Lib.uploadQueueSummary(state.uploads);
    keepFocus(tray, function () {
      clear(tray);
      var tabs = el('div', { role: 'tablist', 'aria-label': t('trayLabel'), className: 'kb-tray-tabs', style: 'display: inline-flex; gap: 4px;' });
      [['uploads', 'trayUploads'], ['import', 'trayImport']].forEach(function (pair) {
        tabs.appendChild(el('button', {
          type: 'button', className: 'kb-tray-tab', role: 'tab', 'data-key': 'tray:' + pair[0],
          'aria-selected': String(state.tray.tab === pair[0]), text: t(pair[1]),
          onClick: function () {
            state.tray.tab = pair[0];
            state.tray.collapsed = false;
            renderTray();
            if (pair[0] === 'import') loadArtifacts();
          }
        }));
      });
      var head = el('div', { className: 'kb-tray-head' }, [tabs, el('span', { className: 'kb-tray-summary', id: 'kb-tray-summary', text: traySummaryText() }), el('span', { className: 'kb-grow' })]);
      if (summary.done || summary.cancelled) head.appendChild(btn({ cls: 'kb-btn kb-btn-quiet', text: t('trayClear'), key: 'tray-clear', onClick: clearFinished }));
      head.appendChild(iconBtn(state.tray.collapsed ? 'chevronUp' : 'chevronDown', state.tray.collapsed ? t('trayExpand') : t('trayCollapse'), function () { state.tray.collapsed = !state.tray.collapsed; renderTray(); }, 'tray-toggle'));
      head.appendChild(iconBtn('close', t('close'), function () { state.tray.visible = false; renderTray(); }, 'tray-close', summary.busy));
      tray.appendChild(head);
      var body = el('div', { className: 'kb-tray-body' });
      if (state.tray.tab === 'uploads') {
        if (!state.uploads.length) body.appendChild(el('div', { className: 'kb-muted', style: 'padding: 12px 4px;', text: t('trayEmpty') }));
        else {
          var list = el('div', { role: 'list', 'aria-label': t('trayUploads') });
          state.uploads.forEach(function (item) { list.appendChild(uploadRow(item)); });
          body.appendChild(list);
        }
      } else {
        body.appendChild(artifactBody());
      }
      tray.appendChild(body);
    });
  }

  function toggleTray() {
    if (!state.tray.visible) { state.tray.visible = true; state.tray.collapsed = false; }
    else state.tray.collapsed = !state.tray.collapsed;
    renderTray();
  }

  /* ------------------------------------------------- import from deliverables */

  function openArtifactPicker() {
    state.tray.visible = true;
    state.tray.tab = 'import';
    state.tray.collapsed = false;
    state.art.target = navCollectionId() || (collectionById(state.art.target) ? state.art.target : 'default');
    renderTray();
    loadArtifacts();
    focusKey(byId('kb-tray'), 'art-search');
  }

  function loadArtifacts() {
    var a = state.art;
    var seq = a.seq + 1;
    a.seq = seq;
    a.loading = true;
    a.error = null;
    if (state.tray.visible && state.tray.tab === 'import') renderTray();
    return api('GET', '/artifacts', undefined, { search: a.search, limit: 50 }).then(function (data) {
      if (seq !== a.seq) return;
      a.items = (data && data.items) || [];
      a.loading = false;
    }).catch(function (error) {
      if (seq !== a.seq) return;
      a.items = [];
      a.loading = false;
      a.error = humanError(error);
    }).then(function () {
      if (state.tray.visible && state.tray.tab === 'import') renderTray();
    });
  }

  function importArtifact(artifact) {
    var a = state.art;
    if (!Lib.validateArtifactId(artifact.id)) return;
    a.busyId = artifact.id;
    a.actionError = '';
    renderTray();
    api('POST', '/documents/from-artifact', { artifactId: artifact.id, collectionId: a.target || navCollectionId() || 'default' }).then(function (result) {
      a.busyId = null;
      if (a.pendingId === artifact.id) { a.pendingId = null; a.pendingName = ''; }
      flash(t('artifactImported', { name: (result && result.name) || artifact.filename || artifact.id }));
      scheduleRefresh();
      renderTray();
    }).catch(function (error) {
      a.busyId = null;
      a.actionError = humanError(error);
      renderTray();
    });
  }

  function artifactBody() {
    var a = state.art;
    var wrap = el('div');
    var input = el('input', { className: 'kb-input', type: 'search', spellcheck: 'false', 'data-key': 'art-search', value: a.search, placeholder: t('artifactSearchPlaceholder'), 'aria-label': t('artifactSearchPlaceholder') });
    input.addEventListener('input', function () { a.search = input.value; });
    input.addEventListener('keydown', function (e) { if (e.key === 'Enter') { e.preventDefault(); a.search = input.value.trim(); loadArtifacts(); } });
    var select = el('select', { className: 'kb-select', 'aria-label': t('artifactTarget'), 'data-key': 'art-target' });
    state.collections.forEach(function (c) { select.appendChild(el('option', { value: c.id, text: c.name, selected: c.id === a.target ? true : null })); });
    select.value = a.target;
    select.addEventListener('change', function () { a.target = select.value; });
    wrap.appendChild(el('div', { className: 'kb-art-tools' }, [
      input,
      btn({ text: t('artifactSearch'), icon: 'search', onClick: function () { a.search = input.value.trim(); loadArtifacts(); } }),
      select
    ]));
    if (a.pendingId) wrap.appendChild(el('div', { className: 'kb-reader-notice', role: 'status' }, [ic('info'), el('span', { text: a.pendingName ? t('artifactPending', { name: a.pendingName }) : t('artifactPendingUnnamed') })]));
    var problem = a.actionError || (a.error ? a.error : '');
    if (problem) wrap.appendChild(el('div', { className: 'kb-field-error', role: 'alert' }, [ic('alert', 14), problem, a.error ? btn({ cls: 'kb-btn kb-btn-quiet', text: t('retry'), icon: 'refresh', onClick: loadArtifacts }) : null]));
    if (a.loading && !a.items.length) { wrap.appendChild(skeleton(3)); return wrap; }
    if (!a.items.length && !a.error) { wrap.appendChild(el('div', { className: 'kb-muted', style: 'padding: 10px 4px;', text: t('artifactEmpty') })); return wrap; }
    a.items.forEach(function (artifact) {
      var pending = a.pendingId && artifact.id === a.pendingId;
      var sub = el('div', { className: 'kb-row-sub' }, [
        artifact.type ? el('span', { text: String(artifact.type) }) : null,
        artifact.taskId !== undefined && artifact.taskId !== null ? el('span', { text: t('artifactTask', { id: artifact.taskId }) }) : null,
        artifact.deliveredAt ? el('span', { text: Lib.formatRelative(artifact.deliveredAt, lang) }) : null,
        pending ? el('span', { className: 'kb-badge', 'data-status': 'indexing', text: t('artifactHighlight') }) : null
      ]);
      var row = el('div', { className: 'kb-art', 'data-pending': pending ? 'true' : null }, [
        el('div', { style: 'min-width: 0;' }, [
          el('div', { className: 'kb-art-name', text: artifact.filename || artifact.path || artifact.id, title: artifact.filename || artifact.path || artifact.id }),
          (artifact.description || artifact.title) ? el('div', { className: 'kb-muted', text: artifact.description || artifact.title }) : null,
          sub
        ]),
        btn({ cls: pending ? 'kb-btn kb-btn-primary' : 'kb-btn', icon: 'plus', text: t('artifactImportBtn'), key: 'art-import-' + artifact.id, disabled: a.busyId === artifact.id, onClick: function () { importArtifact(artifact); } })
      ]);
      wrap.appendChild(row);
    });
    return wrap;
  }

  function requestPendingArtifact(artifactId, filename) {
    if (!Lib.validateArtifactId(artifactId)) return;
    var a = state.art;
    a.pendingId = artifactId;
    a.pendingName = String(filename || '').slice(0, 200);
    a.search = a.pendingName;
    a.actionError = '';
    openArtifactPicker();
    announce(a.pendingName ? t('artifactPending', { name: a.pendingName }) : t('artifactPendingUnnamed'));
  }

  /* ------------------------------------------------------- command palette */

  function isTyping(target) {
    if (!target || !target.tagName) return false;
    var tag = target.tagName;
    return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || Boolean(target.isContentEditable);
  }

  function paletteCommands() {
    var cmds = [];
    function add(id, label, icon, run, keywords) { cmds.push({ id: id, label: label, icon: icon, run: run, keywords: keywords || '' }); }
    add('import', t('cmdImport'), 'upload', function () { openImportPicker(); }, 'upload add 导入 上传');
    add('artifact', t('cmdImportArtifact'), 'package', function () { openArtifactPicker(); }, 'deliverable artifact 交付物 任务');
    add('search', t('cmdFocusSearch'), 'search', function () { byId('kb-search').focus(); }, 'find 搜索 查找');
    if (navCollectionId()) add('scope-here', t('cmdScopeHere'), 'folder', function () { state.scope = 'here'; updateScopeUi(); if (state.search.active) runSearch(); }, 'scope 范围');
    add('scope-all', t('cmdScopeAll'), 'layers', function () { state.scope = 'all'; updateScopeUi(); if (state.search.active) runSearch(); }, 'scope 范围');
    add('refresh', t('cmdRefresh'), 'refresh', function () { refreshAll(); flash(t('refreshed')); }, 'reload 刷新');
    add('new-collection', t('cmdNewCollection'), 'plus', function () { openNewCollection(); }, 'create collection 新建 资料库');
    add('tray', t('cmdToggleTray'), 'upload', function () { toggleTray(); }, 'uploads 托盘 上传');
    add('help', t('cmdShortcuts'), 'help', function () { openHelp(); }, 'keys keyboard 快捷键');
    add('go-all', t('cmdGoAll'), 'layers', function () { selectNav({ kind: 'all', id: null }); }, 'all 全部');
    add('go-recent', t('cmdGoRecent'), 'clock', function () { selectNav({ kind: 'recent', id: null }); }, 'recent 最近');
    state.collections.forEach(function (c) {
      add('go:' + c.id, t('cmdGoCollection', { name: c.name || c.id }), 'folder', function () { selectNav({ kind: 'collection', id: c.id }); }, 'collection 资料库');
    });
    state.docs.slice(0, 40).forEach(function (d) {
      add('doc:' + d.id, t('cmdOpenDoc', { name: d.name || d.id }), 'file', function () { openDoc(d.id, 1, { focus: true }); }, 'document 文档');
    });
    return cmds;
  }

  function openPalette() {
    var p = state.palette;
    if (p.open) return;
    p.open = true;
    p.query = '';
    p.index = 0;
    p.opener = document.activeElement;
    byId('kb-palette').hidden = false;
    var input = byId('kb-palette-input');
    input.value = '';
    renderPalette();
    input.focus();
  }

  function closePalette(restore) {
    var p = state.palette;
    if (!p.open) return;
    p.open = false;
    byId('kb-palette').hidden = true;
    if (restore && p.opener && document.body.contains(p.opener) && p.opener.focus) p.opener.focus();
  }

  function renderPalette() {
    var p = state.palette;
    var list = clear(byId('kb-palette-list'));
    var items = Lib.rankCommands(paletteCommands(), p.query).slice(0, 50);
    p.items = items;
    if (p.index >= items.length) p.index = Math.max(0, items.length - 1);
    if (!items.length) list.appendChild(el('div', { className: 'kb-palette-empty', text: t('paletteEmpty') }));
    items.forEach(function (c, i) {
      var item = el('div', { className: 'kb-palette-item', role: 'option', id: 'kb-pal-' + i, 'aria-selected': String(i === p.index) }, [ic(c.icon || 'command'), el('span', { className: 'kb-palette-label', text: c.label })]);
      item.addEventListener('mousedown', function (e) { e.preventDefault(); runPalette(i); });
      list.appendChild(item);
    });
    var input = byId('kb-palette-input');
    if (items.length) input.setAttribute('aria-activedescendant', 'kb-pal-' + p.index); else input.removeAttribute('aria-activedescendant');
    var selected = list.querySelector('[aria-selected="true"]');
    if (selected && selected.scrollIntoView) selected.scrollIntoView({ block: 'nearest' });
  }

  function runPalette(index) {
    var cmd = state.palette.items && state.palette.items[index];
    if (!cmd) return;
    closePalette(false);
    cmd.run();
  }

  function onPaletteKey(event) {
    var p = state.palette;
    if (event.key === 'Enter') { event.preventDefault(); runPalette(p.index); return; }
    var count = (p.items || []).length;
    var next = Lib.rovingIndex(p.index, count, event.key);
    if (next === -1 || event.key === 'Home' || event.key === 'End') return;
    event.preventDefault();
    p.index = next;
    renderPalette();
  }

  /* ------------------------------------------------------------ shortcut sheet */

  function openHelp() {
    var h = state.help;
    if (h.open) return;
    h.open = true;
    h.opener = document.activeElement;
    byId('kb-help').hidden = false;
    renderHelp();
    byId('kb-help-close').focus();
  }

  function closeHelp() {
    var h = state.help;
    if (!h.open) return;
    h.open = false;
    byId('kb-help').hidden = true;
    if (h.opener && document.body.contains(h.opener) && h.opener.focus) h.opener.focus();
  }

  function renderHelp() {
    var mod = /Mac|iPhone|iPad/.test(navigator.platform || '') ? '⌘' : 'Ctrl';
    var groups = [
      ['helpGlobal', [['shCommand', [mod, 'K']], ['shSearch', ['/']], ['shHelp', ['?']], ['shImport', ['I']], ['shEscape', ['Esc']]]],
      ['helpTree', [['shTreeNav', ['↑', '↓']], ['shTreeExpand', ['←', '→']], ['shTreeRename', ['F2']], ['shTreeDelete', ['Delete']]]],
      ['helpList', [['shListNav', ['↑', '↓', 'Home', 'End']], ['shListOpen', ['Enter']], ['shListSelect', ['Space']], ['shListRange', ['Shift', '↑ / ↓']], ['shListAll', [mod, 'A']], ['shListDelete', ['Delete']]]],
      ['helpReader', [['shReaderPrev', ['[']], ['shReaderNext', [']']], ['shReaderClose', ['Esc']]]]
    ];
    var body = clear(byId('kb-help-body'));
    groups.forEach(function (group) {
      var box = el('section', { className: 'kb-help-group' }, [el('h3', { text: t(group[0]) })]);
      group[1].forEach(function (row) {
        var keys = el('span', { className: 'kb-help-keys' });
        row[1].forEach(function (k) { keys.appendChild(el('kbd', { className: 'kb-kbd', text: k })); });
        box.appendChild(el('div', { className: 'kb-help-row' }, [el('span', { text: t(row[0]) }), keys]));
      });
      body.appendChild(box);
    });
  }

  /* ------------------------------------------------------------------ keyboard */

  function onEscape() {
    if (state.palette.open) { closePalette(true); return true; }
    if (state.help.open) { closeHelp(); return true; }
    if (state.drawer.open) { closeDrawer(); return true; }
    if (state.delConfirm) { closeDelete(); return true; }
    if (state.bulk.mode) { state.bulk.mode = null; renderBulk(); return true; }
    if (state.reader.panel) { state.reader.panel = null; renderReader(); return true; }
    if (state.layout === 'two' && state.treeOpen) { state.treeOpen = false; applyLayout(); return true; }
    if (state.search.active) { exitSearch(true); focusRowSoon(); return true; }
    if (state.selection.ids.length) { state.selection = Lib.selectionEmpty(); state.bulk.mode = null; renderList(); return true; }
    if (state.reader.docId) { closeReader(true); return true; }
    if (state.layout === 'stack' && state.pane === 'tree') { setPane('list'); return true; }
    return false;
  }

  function onGlobalKey(event) {
    var key = event.key;
    if ((event.ctrlKey || event.metaKey) && !event.altKey && key.toLowerCase() === 'k') {
      event.preventDefault();
      if (state.palette.open) closePalette(true); else openPalette();
      return;
    }
    if (key === 'Escape') {
      if (onEscape()) event.preventDefault();
      return;
    }
    if (event.ctrlKey || event.metaKey || event.altKey) return;
    if (state.palette.open || state.help.open) return;
    if (isTyping(event.target)) return;
    if (key === '/') { event.preventDefault(); byId('kb-search').focus(); byId('kb-search').select(); return; }
    if (key === '?') { event.preventDefault(); openHelp(); return; }
    if (key === 'i' || key === 'I') { event.preventDefault(); openImportPicker(); return; }
    if ((key === '[' || key === ']') && state.reader.detail && !state.drawer.open) {
      event.preventDefault();
      goPage(state.reader.page + (key === ']' ? 1 : -1));
    }
  }

  /* ------------------------------------------------------------- drag and drop */

  var dragDepth = 0;

  function showDrop(show) {
    var overlay = byId('kb-drop');
    overlay.hidden = !show;
    if (show) {
      byId('kb-drop-title').textContent = t('dropTitle');
      byId('kb-drop-hint').textContent = t('dropHint', { name: collectionName(uploadTarget()) || '' });
    }
  }

  function onDragEnter(event) {
    if (!Lib.isFileDrag(event.dataTransfer && event.dataTransfer.types)) return;
    event.preventDefault();
    dragDepth += 1;
    showDrop(true);
  }

  function onDragOver(event) {
    if (!Lib.isFileDrag(event.dataTransfer && event.dataTransfer.types)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = 'copy';
  }

  function onDragLeave(event) {
    if (!Lib.isFileDrag(event.dataTransfer && event.dataTransfer.types)) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) showDrop(false);
  }

  function onDrop(event) {
    if (!Lib.isFileDrag(event.dataTransfer && event.dataTransfer.types)) return;
    event.preventDefault();
    dragDepth = 0;
    showDrop(false);
    var files = event.dataTransfer.files;
    if (!files || !files.length) return;
    var treeItem = event.target.closest && event.target.closest('.kb-tree-item[data-coll]');
    var target = treeItem ? treeItem.getAttribute('data-coll') : null;
    addFiles(files, target ? { collectionId: target } : {});
  }

  /* ---------------------------------------------------- host: focus + messages */

  function ensureCollections() {
    return state.collections.length ? Promise.resolve() : loadCollections();
  }

  function handleFocusIntent(intent) {
    if (!intent || typeof intent !== 'object' || !Lib.validateDocumentId(intent.id)) return;
    if (intent.kind === 'document') {
      ensureCollections().then(function () { return openDoc(intent.id, 1, { focus: false }); }).then(function () {
        var d = state.reader.detail;
        if (d && d.id === intent.id && state.layout !== 'stack' && d.collectionId && collectionById(d.collectionId) && navCollectionId() !== d.collectionId) {
          state.activeId = intent.id;
          selectNav({ kind: 'collection', id: d.collectionId });
        }
      });
    } else if (intent.kind === 'collection') {
      ensureCollections().then(function () {
        if (collectionById(intent.id)) selectNav({ kind: 'collection', id: intent.id });
      });
    }
  }

  function pollFocus() {
    if (!access || state.focusStopped) return;
    var delay = 400;
    fetch(focusUrl + Lib.buildQuery({ after: state.focusSeq, wait: 20000 }), {
      method: 'GET',
      headers: { 'x-knowledge-access': access },
      cache: 'no-store'
    }).then(function (response) {
      if (!response.ok) throw new Error('focus poll failed');
      return response.json();
    }).then(function (data) {
      var intent = data && data.intent;
      if (intent && typeof intent.seq === 'number' && intent.seq > state.focusSeq) {
        state.focusSeq = intent.seq;
        handleFocusIntent(intent);
      }
    }).catch(function () { delay = 2500; }).then(function () {
      if (!state.focusStopped) window.setTimeout(pollFocus, delay);
    });
  }

  function pendingFromMessage(data) {
    if (!data || typeof data !== 'object') return;
    if (data.type === 'xgrass.knowledgePendingArtifact' && typeof data.artifactId === 'string') {
      requestPendingArtifact(data.artifactId, typeof data.filename === 'string' ? data.filename : '');
    }
  }

  function onWindowMessage(event) {
    if (!window.parent || window.parent === window || event.source !== window.parent) return;
    pendingFromMessage(event.data);
  }

  function connectNativeBridge() {
    if (window.parent !== window) return;
    var native = window.xgrassTasksNative;
    if (!native || typeof native.postMessage !== 'function') return;
    try {
      native.onmessage = function (event) {
        var data = event && event.data;
        if (typeof data === 'string') {
          try { data = JSON.parse(data); } catch (error) { return; }
        }
        pendingFromMessage(data);
      };
      native.postMessage(JSON.stringify({ type: 'xgrass.tasksReady' }));
    } catch (error) { /* ignore */ }
  }

  function readStoredPending() {
    try {
      var raw = window.localStorage.getItem('xgrass.knowledgePendingArtifact');
      if (!raw) return;
      window.localStorage.removeItem('xgrass.knowledgePendingArtifact');
      var value = JSON.parse(raw);
      if (value && typeof value.artifactId === 'string' && Lib.validateArtifactId(value.artifactId)) {
        state.pendingBoot = { artifactId: value.artifactId, filename: typeof value.filename === 'string' ? value.filename : '' };
      }
    } catch (error) { /* storage unavailable or malformed */ }
  }

  /* ----------------------------------------------------------- theme + locale */

  function relocalize() {
    applyStatic();
    applyLayout();
    renderConn();
    renderFoot();
    renderTree();
    renderListHead();
    renderList();
    renderReader();
    renderDrawer();
    renderTray();
    if (state.help.open) renderHelp();
    if (state.palette.open) renderPalette();
    if (!byId('kb-drop').hidden) showDrop(true);
  }

  function startTheme() {
    if (!Theme) return;
    Theme.onChange(function (view) {
      if (view.locale === lang) return;
      lang = view.locale;
      relocalize();
    });
    Theme.start();
  }

  /* --------------------------------------------------------------------- init */

  function wire() {
    var input = byId('kb-search');
    byId('kb-search-form').addEventListener('submit', function (e) { e.preventDefault(); runSearch(); });
    input.addEventListener('input', function () {
      byId('kb-search-clear').hidden = !input.value;
      window.clearTimeout(state.search.timer);
      state.search.timer = window.setTimeout(runSearch, 280);
    });
    input.addEventListener('keydown', function (e) {
      if (e.key === 'Escape') {
        e.stopPropagation();
        e.preventDefault();
        if (input.value || state.search.active) { exitSearch(true); }
        input.blur();
        focusRowSoon();
      } else if (e.key === 'ArrowDown') {
        e.preventDefault();
        var hit = byId('kb-list-body').querySelector(state.search.active ? '.kb-hit' : '.kb-row[tabindex="0"]');
        if (hit) hit.focus();
      }
    });
    byId('kb-search-clear').addEventListener('click', function () { exitSearch(true); input.focus(); });
    byId('kb-scope-here').addEventListener('click', function () {
      if (!navCollectionId()) return;
      state.scope = 'here';
      updateScopeUi();
      if (state.search.active) runSearch();
    });
    byId('kb-scope-all').addEventListener('click', function () {
      state.scope = 'all';
      updateScopeUi();
      if (state.search.active) runSearch();
    });
    byId('kb-sort').addEventListener('change', function (e) {
      var parts = String(e.target.value).split(':');
      state.sortKey = parts[0] || 'time';
      state.sortDir = parts[1] || 'desc';
      renderList();
    });
    byId('kb-import').addEventListener('click', openImportPicker);
    byId('kb-palette-btn').addEventListener('click', openPalette);
    byId('kb-help-btn').addEventListener('click', openHelp);
    byId('kb-help-close').addEventListener('click', closeHelp);
    byId('kb-file-input').addEventListener('change', function (e) {
      var field = e.target;
      var replaceId = state.pendingReplace;
      state.pendingReplace = null;
      var files = field.files;
      if (files && files.length) addFiles(files, replaceId ? { replaceDocumentId: replaceId } : {});
      field.value = '';
    });
    byId('kb-nav-toggle').addEventListener('click', function () {
      if (state.layout === 'stack') setPane(state.pane === 'tree' ? 'list' : 'tree');
      else { state.treeOpen = !state.treeOpen; applyLayout(); if (state.treeOpen) focusKey(byId('kb-tree'), state.treeFocus); }
    });
    byId('kb-back').addEventListener('click', function () {
      if (state.pane === 'reader') closeReader(true);
      else setPane('list');
    });
    byId('kb-tree').addEventListener('keydown', onTreeKey);
    byId('kb-drawer-scrim').addEventListener('click', closeDrawer);
    byId('kb-drawer').addEventListener('keydown', function (e) { trapTab(byId('kb-drawer'), e); });
    byId('kb-palette').addEventListener('keydown', function (e) { trapTab(byId('kb-palette'), e); });
    byId('kb-help').addEventListener('keydown', function (e) { trapTab(byId('kb-help'), e); });
    byId('kb-palette').addEventListener('mousedown', function (e) { if (e.target === byId('kb-palette')) closePalette(true); });
    byId('kb-help').addEventListener('mousedown', function (e) { if (e.target === byId('kb-help')) closeHelp(); });
    var palInput = byId('kb-palette-input');
    palInput.addEventListener('input', function () { state.palette.query = palInput.value; state.palette.index = 0; renderPalette(); });
    palInput.addEventListener('keydown', onPaletteKey);
    document.addEventListener('keydown', onGlobalKey);
    window.addEventListener('dragenter', onDragEnter);
    window.addEventListener('dragover', onDragOver);
    window.addEventListener('dragleave', onDragLeave);
    window.addEventListener('drop', onDrop);
    window.addEventListener('resize', function () {
      var before = state.layout;
      applyLayout();
      if (before !== state.layout) {
        if (state.layout === 'full') state.treeOpen = false;
        if (state.layout !== 'stack' && state.pane !== 'list') state.pane = 'list';
        applyLayout();
        updateScopeUi();
      }
    });
    window.addEventListener('beforeunload', function () { state.focusStopped = true; });
  }

  function init() {
    Icons.hydrate(document);
    startTheme();
    applyStatic();
    applyLayout();
    renderConn();
    renderFoot();
    renderTree();
    renderListHead();
    renderList();
    renderReader();
    renderDrawer();
    renderTray();
    wire();
    if (!access) return;
    window.addEventListener('message', onWindowMessage);
    readStoredPending();
    connectNativeBridge();
    loadCollections().then(function () {
      if (state.pendingBoot) {
        var p = state.pendingBoot;
        state.pendingBoot = null;
        requestPendingArtifact(p.artifactId, p.filename);
      }
    });
    loadList(false);
    pollFocus();
  }

  if (document.readyState === 'loading') {
    document.addEventListener('DOMContentLoaded', init);
  } else {
    init();
  }
})();
