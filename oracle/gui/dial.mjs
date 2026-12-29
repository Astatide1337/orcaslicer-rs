// Runs the original Speed Dial page code (resources/web/dialog/SpeedDial/speeddial.js) without a DOM.
// node oracle/gui/dial.mjs REFERENCE cases [SEED COUNT]   test cases for crates/gui/src/dial/cases.jsonl
// node oracle/gui/dial.mjs REFERENCE fold                 crates/gui/src/dial/fold.tsv
// node oracle/gui/dial.mjs REFERENCE commands             crates/gui/src/dial/commands.tsv
import fs from 'node:fs';
import vm from 'node:vm';
const [root, what, seed = '1', count = '60'] = process.argv.slice(2);
const web = root + '/resources/web/';
const page = vm.createContext({ window: {}, document: undefined, console, setTimeout, Date });
for (const file of ['js/fuzzy-search.js', 'dialog/SpeedDial/speeddial.js'])
  vm.runInContext(fs.readFileSync(web + file, 'utf8'), page);

if (what === 'fold') {
  // Letters whose folded form is not their plain lower case.
  const out = [];
  for (let u = 0x80; u < 0x10000; u++) {
    const c = String.fromCharCode(u), n = page.NormText(c, false), low = c.toLowerCase();
    if (n !== (low.length === 1 ? low : c)) out.push(c + n);
  }
  console.log(out.join('\t'));
} else if (what === 'commands') {
  const cpp = fs.readFileSync(root + '/src/slic3r/GUI/NativeCommands.cpp', 'utf8');
  const s = '\\s*';
  const rows = [];
  const call = new RegExp(`\\b(add_with_icon|add|add_primitive)\\(${s}"(\\w+)",${s}L\\("([^"]+)"\\),${s}(?:L\\("([^"]+)"\\)|"(\\w+)")(?:,${s}"([\\w-]+)")?`, 'g');
  const view = /\{"(view_\w+)", "\w+", L\("([^"]+)"\)\}/g;
  for (const m of cpp.matchAll(call)) {
    const input = /^\s+"(percent|tab)"\);/m.exec(cpp.slice(m.index, cpp.indexOf('\n\n', m.index)))?.[1] ?? '';
    rows.push([m.index, m[2], m[3], m[4] ?? 'Add Primitive', input, m[1] === 'add_primitive' ? m[5] : m[6] ?? '']);
  }
  for (const m of cpp.matchAll(view)) rows.push([m.index, m[1], m[2], 'View', '', '']);
  const menu = fs.readFileSync(root + '/src/slic3r/GUI/GUI_Factories.cpp', 'utf8');
  const at = cpp.indexOf('"add_handy_"');
  for (const m of menu.matchAll(/^\s+\{"(\w+)",\s+L\("([^"]+)"\),\s+\{([^}]*)\}/gm))
    rows.push([at, 'add_handy_' + m[1], m[2], 'Add Handy models', '', '', m[3].replace(/[" ]/g, '')]);
  rows.sort((a, b) => a[0] - b[0]);
  for (const r of rows) console.log(r.slice(1).join('\t'));
} else {
  let state = Number(seed);
  const random = n => (state = (state * 48271) % 2147483647) % n;
  const pick = a => a[random(a.length)];
  const words = ['Inner wall', 'Outer wall speed', 'Reverse on even', 'Auto-Orient', 'Layer height', 'Export G-code',
    'Geschwindigkeit innere Wand', 'Température du plateau', 'Go to Plate 2', 'Stützstrukturen', '速度', '첫 레이어', 'İnce duvar',
    'GCODE OPTIMIZER', 'iRoNiNg pRo', 'Ångström–test 10–25%', 'my_plugin_v2', '100% (fast)', 'Advanced', 'Mode: Expert'];
  const paths = ['Process : Quality : Layers', 'Process : Speed : Acceleration', 'Filament : Cooling', 'Printer', 'Prozess : Qualität', 'OrcaSlicer', ''];
  const queries = ['', ' ', 'speed', 'inner', 'orient', 'speed acceleration inner', 'plugin', 'advanced', 'expert wall', 'developer', 'wand',
    'stutz', 'temp plat', '10-25', '100%', '(fast)', 'layr', 'ex', 'proc qual', 'go to', 'STÜTZ', '速', 'g', 'lay ', 'ince', 'gcode optimizer', 'x y z', 'e'];
  const action = i => {
    const kind = random(6) ? 'command' : 'plugin';
    const a = { id: `${kind}:${i}`, title: pick(words) + (random(3) ? '' : ' ' + random(4)), source: pick(paths),
      group: random(3) ? '' : pick(['Commands', 'Slice & Export', 'Ansicht', 'object']), kind, input: '', icon: '',
      full_label: random(4) ? '' : pick(words), mode: pick(['simple', 'simple', 'advanced', 'expert', 'develop']) };
    for (const k of ['title', 'group', 'source', 'full_label']) if (!random(4)) a[k + '_en'] = pick(words);
    return a;
  };
  const plain = v => JSON.parse(JSON.stringify(v ?? null));
  for (let n = 0; n < Number(count); n++) {
    const actions = Array.from({ length: random(18) }, (_, i) => action(i));
    const recent = actions.filter(() => !random(4)).slice(0, 5);
    const favourites = Array.from({ length: random(7) }, () => 'command:' + random(20));
    const wire = plain({ actions, recent: recent.map(a => a.id), favourites });
    const user = pick(['simple', 'advanced', 'expert', 'develop']);
    const runs = [];
    for (const query of [pick(queries), pick(queries), pick(queries), '']) {
      const list = page.commandList(actions, recent, query);
      const rows = list.map((a, i) => {
        const mi = query.trim() ? page.matchIndex[a.id] : null;
        const isRecent = !query.trim() && i < recent.length && recent[i].id === a.id;
        const showPlugin = a.kind === 'plugin' && (query.trim() || isRecent);
        const eyebrow = page.actionEyebrow(a, query, isRecent);
        const eyebrowMatch = mi ? (showPlugin ? mi.plugin : mi.useEyebrowGroup ? mi.group : mi.source) : null;
        return plain([a.id, mi ? mi.title : null, eyebrow, eyebrowMatch, page.englishBreadcrumb(a, mi),
          page.englishHint(a, mi, mi ? mi.title || eyebrowMatch : null), page.modeBadge(a, user)]);
      });
      runs.push({ query, rows, sections: plain(page.commandSections(list, recent.length, query)),
        completion: plain(page.completionFor(query, list)) });
    }
    const tabs = Array.from({ length: random(6) }, () => ({ id: pick(['home', 'prepare', 'preview', 'monitor', 'my_page x']), title: pick(['', ' ', 'Gerät', 'Vorschau', 'Prepare']) }));
    for (const t of tabs) if (!random(2)) t.title_en = pick(['Device', 'Preview']);
    const tab = pick(['', 'dev', 'pre', 'hom', 'gerat', 'x', 'vor']);
    const matched = page.filterTabs(tabs, tab).map(t => plain([page.tabTitle(t), page.tabAliasHint(t, tab)]));
    const steps = [];
    let sel = { zone: 'list', i: 0 };
    const [rows, favs] = [random(5), random(4)];
    for (let k = 0; k < 8; k++) {
      const key = pick(['ArrowDown', 'ArrowUp', 'ArrowUp', 'ArrowLeft', 'ArrowRight']);
      sel = page.nextSel(sel, key, rows, favs);
      steps.push([key, sel.zone, sel.i]);
    }
    console.log(JSON.stringify({ ...wire, user, runs, visible: plain(page.visibleFavourites(favourites, actions)),
      tabs, tab, matched, rows, favs, steps }));
  }
}
