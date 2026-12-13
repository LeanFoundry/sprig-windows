/* Sprig loads this page in a hidden view of a space's profile and calls sprigAdd or sprigMark. It
   changes bookmarks through chrome.bookmarks, so the browser keeps its own store consistent and
   extensions such as Bookmark Sidebar and Floccus see the change at once. */
'use strict';

const reply = (msg) => window.chrome.webview.postMessage(JSON.stringify(msg));

/* items: [{url, title, folder}] with folder like "Imported from Chrome/Bookmarks bar/Dev", created
   under Other favorites as needed. Addresses already bookmarked anywhere are skipped, so importing
   the same profile twice adds nothing. */
window.sprigAdd = async function (job, items) {
  let added = 0;
  try {
    const [root] = await chrome.bookmarks.getTree();
    const known = new Set();
    const walk = (n) => { if (n.url) known.add(n.url); (n.children || []).forEach(walk); };
    walk(root);
    const other = root.children[1] || root.children[0];
    const folders = new Map();
    const folder = async (path) => {
      if (folders.has(path)) return folders.get(path);
      const cut = path.lastIndexOf('/');
      const parent = cut < 0 ? other.id : await folder(path.slice(0, cut));
      const name = cut < 0 ? path : path.slice(cut + 1);
      const children = await chrome.bookmarks.getChildren(parent);
      const found = children.find((c) => !c.url && c.title === name);
      const id = found ? found.id : (await chrome.bookmarks.create({ parentId: parent, title: name })).id;
      folders.set(path, id);
      return id;
    };
    for (const it of items) {
      if (known.has(it.url)) continue;
      known.add(it.url);
      await chrome.bookmarks.create({ parentId: await folder(it.folder || 'Imported'), title: it.title || it.url, url: it.url });
      added++;
    }
    reply({ cmd: 'bookmarks-added', job, added, all: await everything() });
  } catch (e) {
    reply({ cmd: 'bookmarks-added', job, added, error: String(e && e.message || e) });
  }
};

/* The star: {url, title, on}. On adds the page under Other bookmarks unless it is bookmarked
   already; off removes every bookmark of the page, wherever it is filed. */
window.sprigMark = async function (job, p) {
  let added = 0;
  try {
    const found = await chrome.bookmarks.search({ url: p.url });
    if (p.on && !found.length) {
      const [root] = await chrome.bookmarks.getTree();
      const other = root.children[1] || root.children[0];
      await chrome.bookmarks.create({ parentId: other.id, title: p.title || p.url, url: p.url });
      added = 1;
    } else if (!p.on) {
      for (const b of found) await chrome.bookmarks.remove(b.id);
    }
    reply({ cmd: 'bookmarks-added', job, added, all: await everything() });
  } catch (e) {
    reply({ cmd: 'bookmarks-added', job, added, error: String(e && e.message || e) });
  }
};

/* Every bookmark with its folder path. Only web addresses, like the Bookmarks file reader in
   sprig-core. */
async function everything() {
  const all = [];
  const flat = (n, path) => {
    if (/^https?:\/\//.test(n.url || '')) all.push({ url: n.url, title: n.title, folder: path });
    const here = n.parentId === undefined || n.parentId === '0' ? path : (path ? path + '/' : '') + n.title;
    (n.children || []).forEach((c) => flat(c, n.url ? path : here));
  };
  flat((await chrome.bookmarks.getTree())[0], '');
  return all;
}

reply({ cmd: 'bookmarks-ready' });
