// Runs the original pages of the setup guide on random catalogues and records what they show.
// node pages.mjs REFERENCE JSDOM_DIR > pages.jsonl
import {readFileSync} from 'node:fs';
import {createRequire} from 'node:module';
const [reference, jsdom] = process.argv.slice(2);
const {JSDOM} = createRequire(jsdom + '/package.json')('jsdom');
const web = reference + '/resources/web/';
const read = name => readFileSync(web + name, 'utf8');

let state = 1;
const random = n => {
	state = (state * 48271) % 2147483647;
	return state % n;
};
const pick = list => list[random(list.length)];
const some = (list, n) => list.filter(() => random(n) == 0);

function page(number) {
	const html = read(`guide/${number}/index.html`).replace(/<script[^>]*><\/script>/g, '').replace(/<link[^>]*>/g, '');
	const dom = new JSDOM(html, {runScripts: 'outside-only', url: 'http://localhost/'});
	const w = dom.window;
	w.sent = [];
	w.eval(read('include/jquery-3.6.0.min.js'));
	const common = read('guide/js/common.js');
	w.eval(`function SendWXMessage(m) { sent.push(JSON.parse(m)); } function TranslatePage() {}
		function T(key, text) { return text; }
		Array.prototype.in_array = function(e) { return this.includes(e); };
		// jsdom has no layout: an element is visible unless a parent is hidden.
		$.expr.pseudos.visible = e => { for (; e && e.style; e = e.parentNode) if (e.style.display == 'none') return false; return true; };
		Element.prototype.scrollTo = () => {};`);
	w.eval(read(`guide/${number}/common.js`) + read(`guide/${number}/${number}.js`));
	return w;
}

const brands = ['BBL', 'Custom', 'Prusa', 'anker', 'RatRig', 'OrcaArena', 'MagicMaker', 'RolohaunDesign'];
const makers = ['Generic', 'Bambu Lab', 'eSUN', 'Polymaker', 'esun', ''];
const types = ['PLA', 'ABS', 'PETG', 'PET', 'TPU', 'PC', 'PLA-CF', 'pla', 'PVA'];
function catalogue() {
	const model = [], filament = {};
	for (const vendor of some(brands, 2).concat('Prusa')) {
		if (model.some(m => m.vendor == vendor)) continue;
		for (let i = 0; i <= random(4); i++) {
			const label = {BBL: 'Bambu Lab', Custom: 'Generic', OrcaArena: 'Orca Arena', MagicMaker: 'MM', RolohaunDesign: 'Rolohaun'}[vendor] ?? pick([vendor, vendor.toUpperCase(), 'My']);
			const name = `${label} ${pick(['X1', 'A1 mini', 'mini', 'MK4', 'Klipper Printer'])} ${i}`;
			model.push({vendor, model: name, name, cover: '', nozzle_selected: '',
				nozzle_diameter: some(['0.2', '0.4', '0.6'], 2).join(';') || '0.4', materials: ''});
		}
	}
	const all = model.flatMap(m => m.nozzle_diameter.split(';').map(n => `[${m.model}++${n}]`));
	for (let i = 0; i < 40; i++) {
		const vendor = pick(makers), type = pick(types);
		const name = `${vendor} ${type}${pick(['', ' Basic', ' Silk'])}${pick(['', ' @System', ' @base', ' @X1 0.4', '@A1'])}`.trim();
		filament[name] = {name, vendor, type, models: random(4) ? some(all, 4).join('') : '', selected: random(5) ? 0 : 1};
	}
	const names = Object.keys(filament).sort();
	for (const m of model) m.materials = some(names, 12).join(';');
	return {model, filament: Object.fromEntries(names.map(n => [n, filament[n]]))};
}

for (let seed = 1; seed <= 60; seed++) {
	state = seed * 7919;
	const profile = catalogue();
	const out = {profile: structuredClone(profile), printers: [], filaments: []};

	// Printers: search, single cards and whole vendors.
	let w = page(21);
	const nozzles = m => some(m.nozzle_diameter.split(';'), 2).join(';');
	for (const m of profile.model) m.nozzle_selected = random(3) ? '' : nozzles(m);
	out.selected = profile.model.map(m => m.nozzle_selected);
	w.eval('InitGlobalVariables()');
	w.HandleModelList(structuredClone(profile));
	const cards = () => [...w.document.querySelectorAll('.OneVendorBlock')].map(b => [b.getAttribute('vendor'),
		b.querySelector('.BlockBanner a').textContent, b.querySelector('.modelCount').textContent,
		[...b.querySelectorAll('.PrinterBlock')].map(c => [c.querySelector('.ModelCheckBox').getAttribute('model'),
			c.querySelector('.PName').textContent.trim(), c.querySelector('.ModelCheckBoxSelected') != null])]);
	out.printers.push([['start'], cards()]);
	for (let i = 0; i < 8; i++) {
		const shown = cards();
		let step;
		if (random(3) == 0) step = ['search', pick(['', 'x1', 'mini a1', 'PRUSA', 'lab', 'zzz', 'bbl x'])];
		else if (!shown.length) step = ['search', ''];
		else if (random(4) == 0) step = ['vendor', pick(shown)[0]];
		else { const v = pick(shown); step = ['model', v[0], pick(v[3])[0]]; }
		if (step[0] == 'search') w.FilterModelList(step[1]);
		else if (step[0] == 'vendor') { w.ChooseVendor(step[1]); w.UpdateVendorCheckbox(step[1]); }
		else w.ChooseModel(step[1], step[2]);
		out.printers.push([step, cards()]);
	}
	w.OnExitFilter();
	out.models = Object.keys(w.sent.at(-1).data).sort();

	// Filaments of the chosen printers.
	for (const m of profile.model) {
		m.nozzle_selected = out.models.includes(m.model) ? m.nozzle_diameter : '';
		if (m.nozzle_selected) for (const name of m.materials.split(';')) if (profile.filament[name]) profile.filament[name].selected = 1;
	}
	w = page(22);
	w.eval(`HandleStudio(${JSON.stringify({command: 'response_userguide_profile', response: profile})}); initInputEvents();`);
	const rows = id => [...w.document.querySelectorAll(`#${id} .CValues label`)].slice(1).map(l => l.textContent);
	out.columns = ['MachineList', 'FilatypeList', 'VendorList'].map(rows);
	const items = () => [w.$('.list-item-count').text(), [...w.document.querySelectorAll('#ItemBlockArea .MItem')].map(l => [
		l.textContent, l.querySelector('input').checked, l.style.display != 'none' && l.style.position != 'absolute'])];
	out.filaments.push([['start'], items()]);
	for (let i = 0; i < 14; i++) {
		const column = random(3), id = ['MachineList', 'FilatypeList', 'VendorList'][column];
		const labels = rows(id);
		const names = items()[1];
		let step = pick([['toggle', column, random(Math.max(labels.length, 1))], ['column', column], ['text', pick(['', 'pla', 'silk ', '::checked', '::unchecked', 'zz'])],
			['all', 1], ['all', 0], ['item', random(Math.max(names.length, 1))], ['usual']]);
		if (step[0] == 'toggle' && !labels.length || step[0] == 'item' && !names.length) step = ['usual'];
		const click = e => e.click();
		if (step[0] == 'toggle') click(w.document.querySelectorAll(`#${id} .CValues input`)[step[2] + 1]);
		if (step[0] == 'toggle') w.eval(['MachineClick()', 'FilaClick()', 'VendorClick()'][column]);
		if (step[0] == 'column') { click(w.document.querySelector(`#${id} .CValues input`)); w.eval(['ChooseAllMachine()', 'ChooseAllFilament()', 'ChooseAllVendor()'][column]); }
		if (step[0] == 'text') { const bar = w.document.querySelector('.cbr-filter-bar'); bar.value = step[1]; bar.dispatchEvent(new w.Event('input')); }
		if (step[0] == 'all') w.SelectAllFilament(step[1]);
		if (step[0] == 'item') { click(w.document.querySelectorAll('#ItemBlockArea input')[step[1]]); w.UpdateStats(); }
		if (step[0] == 'usual') w.ChooseDefaultFilament();
		out.filaments.push([step, items()]);
	}
	w.sent = [];
	const accepted = w.ResponseFilamentResult();
	out.chosen = accepted ? [...new Set(w.sent.at(-1).data.filament)].sort() : null;
	console.log(JSON.stringify(out));
	w.close();
}
