// Writes web-parity.json: what the relay's web page works out for a few hundred boards, views and
// files, taken from the page's own code. The canvas crate is tested against it, so the Mac app and
// the page lay a library out the same way. Run again when the page's rules change:
//   node canvas/tests/web-parity.mjs
import { readFileSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'

const here = dirname(fileURLToPath(import.meta.url))
const page = readFileSync(join(here, '../../web/index.html'), 'utf8')
function chunk(from, to) {
	const a = page.indexOf('\n' + from)
	const b = page.indexOf('\n' + to, a + 1)
	if (a < 0 || b < 0) throw new Error(`The page has no ${a < 0 ? from : to}`)
	return page.slice(a, b)
}
const code = `
	const CW = 240, GAP = 30, CAP = 30, PAD = 38, ROOM = [2 * CW, 280], READ = 600000
	let innerWidth = 1440, innerHeight = 900, layers = [], home = null, aimed = null, full = null
	const clamp = (v, lo, hi) => Math.min(hi, Math.max(lo, v))
	const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c])
	const ratio = (it) => it.ratio
	const kindOf = (it) => it.k
	const beside = () => null
	const fileURL = () => '', size = (n) => n + ' B', plural = (n, w) => n + ' ' + w, ext = (name) => (name.includes('.') ? name.split('.').pop().slice(0, 5) : 'file')
	const kids = (b) => layers.filter((L) => L.under === b)
	const layerAt = (b, id) => layers.find((L) => L.under === b && L.id === id) ?? null
	const sizeOf = (L) => ({ w: L.w, h: L.h })
	const frameOf = () => ({ left: 0, top: 0, w: innerWidth, h: innerHeight })
	const fingers = { matches: false }
	const root = { V: { s: { x: { to: 0 }, y: { to: 0 }, k: { to: 1 } } } }
	const viewIs = (v) => v && Math.abs(root.V.s.x.to - v.x) + Math.abs(root.V.s.y.to - v.y) < 1 && Math.abs(root.V.s.k.to - v.k) < 0.0005
	const fullRect = () => full
	const aim = (V, to) => (aimed = to)
	${chunk('\tconst kept = new Map()', '\t// Motion.')}
	${chunk('\tfunction cutOf(L) {', '\tfunction drawCard(')}
	${chunk('\tfunction bound(b, x, y, k) {', '\tfunction zoomTo(')}
	${chunk('\tfunction reveal(L) {', '\t// Drawing a board.')}
	${chunk('\tfunction geometry(it) {', '\tfunction stageHTML(')}
	${chunk('\tconst SLASH =', '\tconst SHOWN_AS_IS')}
	${chunk('\tfunction inline(text) {', '\t// Cards')}
	return {
		spots, kept, fit, pushed, unpush, reach, bound, fitted, geometry, highlight, inline, parseCSV, grid, whole,
		win: (w, h) => ((innerWidth = w), (innerHeight = h)),
		open: (list) => (layers = list),
		reveal(r, was) {
			full = r; home = null; aimed = null
			Object.assign(root.V.s, { x: { to: was.x }, y: { to: was.y }, k: { to: was.k } })
			reveal({})
			return aimed ?? was
		},
	}`
const web = new Function(code)()

// A small generator of the same numbers every run.
let seed = 20261205
const rnd = () => ((seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296)
const between = (lo, hi) => lo + rnd() * (hi - lo)
const whole = (lo, hi) => Math.floor(between(lo, hi + 1))
const pick = (list) => list[whole(0, list.length - 1)]
const SHAPES = [1.3, 1.25, 16 / 9, 0.77, 0.8, 1.05, 1.9, 0.42, 2.6, 1.5, 0.6667]
const WINS = [[1440, 900], [1120, 740], [760, 520], [700, 900], [2400, 1100], [390, 844]]
const posOf = (L) => Object.fromEntries([...L.pos].map(([id, p]) => [id, [p.x, p.y, p.h, p.ph, !!p.loose]]))
const boxOf = (r) => [r.x0, r.y0, r.x1, r.y1]

function things(n, first, placed) {
	return Array.from({ length: n }, (_, i) => {
		const folder = rnd() < 0.2
		const at = placed && rnd() < placed ? { x: whole(-400, 2400), y: whole(-300, 1800) } : { x: null, y: null }
		return { id: first + i, kind: folder ? 'folder' : 'file', name: pick(['notes', 'plan', 'tower', 'azulejo', 'receipt', 'b2', 'a10']) + ' ' + whole(0, 9) + (folder ? '' : '.md'), mtime: 1800000000 + whole(0, 40), ratio: folder ? 1.3 : pick(SHAPES), ...at }
	})
}
const out = { layouts: [], rooms: [], views: [], geometry: [], reveals: [], highlights: [], inlines: [], tables: [], wholes: [] }

for (let n = 0; n < 90; n++) {
	web.kept.clear()
	const own = things(whole(0, 26), 10, pick([0, 0, 0.5, 1]))
	const extra = things(pick([0, 0, 1, 3, 5]), 100, 0)
	const mode = pick([null, null, null, 'raw', 'columns'])
	const steps = []
	// The same board in two or three windows, one after the other: it keeps its columns while it can.
	for (const [w, h] of [pick(WINS), pick(WINS), pick(WINS)].slice(0, whole(1, 3))) {
		web.win(w, h)
		const L = web.spots(own, extra, 7, mode ?? undefined)
		steps.push({ win: [w, h], pos: posOf(L), rect: boxOf(L.box), loose: L.mark ? [L.mark.x, L.mark.y] : null, arranged: L.arranged })
	}
	out.layouts.push({ own, extra, mode, steps })
}

for (let n = 0; n < 80; n++) {
	web.kept.clear()
	web.win(...pick(WINS))
	const own = things(whole(2, 18), 10, pick([0, 0, 1]))
	const L = web.spots(own, n % 3 ? [] : things(2, 100, 0), 7)
	const b = { layout: L }
	const ids = [...L.pos.keys()]
	const open = [{ id: pick(ids), under: b, w: whole(240, 1300), h: whole(120, 900) }]
	// The page opens one folder on a board at a time. One that is closing as another opens makes two.
	if (rnd() < 0.3) open.push({ id: pick(ids.filter((id) => id !== open[0].id)), under: b, w: whole(240, 700), h: whole(120, 500) })
	web.open(open)
	const points = Array.from({ length: 14 }, () => {
		const [x, y, h] = [whole(-300, 2600), whole(-300, 2200), pick([210, 330, 157, 601])]
		return { at: [x, y, h], pushed: web.pushed(b, x, y, h), unpush: web.unpush(b, x, y, h) }
	})
	out.rooms.push({ pos: posOf(L), loose: L.mark ? [L.mark.x, L.mark.y] : null, open: open.map((o) => [o.id, o.w, o.h]), points, reach: boxOf(web.reach(b)), fit: (({ k, x, y }) => [k, x, y])(web.fit(L.box, 240, 185, 14, 0.42)) })
	web.open([])
}

for (let n = 0; n < 60; n++) {
	const [w, h] = pick(WINS)
	web.win(w, h)
	web.kept.clear()
	const L = web.spots(things(whole(1, 40), 10, pick([0, 1])), [], 7)
	const b = { layout: L }
	const view = (v) => [v.x, v.y, v.k]
	const at = [between(-3000, 3000), between(-3000, 3000), between(0.1, 3)]
	out.views.push({ win: [w, h], rect: boxOf(web.reach(b)), fitted: view(web.fitted(b)), all: view(web.fitted(b, true)), at, bound: web.bound(b, ...at) })
	const r = { x: whole(-200, 1800), y: whole(-200, 1400), w: whole(480, 2600), h: whole(280, 1900) }
	const was = { x: between(-900, 600), y: between(-700, 400), k: between(0.3, 1.4) }
	out.reveals.push({ win: [w, h], r: [r.x, r.y, r.w, r.h], was: view(was), to: view(web.reveal(r, was)) })
}

for (const k of ['image', 'video', 'audio', 'pdf', 'md', 'table', 'code', 'text', 'other'])
	for (const [w, h] of WINS)
		for (const r of [0.42, 0.77, 1.25, 2.6]) {
			web.win(w, h)
			const g = web.geometry({ k, ratio: r })
			out.geometry.push({ kind: k, ratio: r, win: [w, h], stage: [g.left, g.top, g.w, g.h], info: [g.info.left, g.info.top, g.info.w, g.info.h] })
		}

// Text. The page makes HTML; here it is read back as the parts it coloured, counted in bytes.
const unesc = (s) => s.replace(/&(amp|lt|gt|quot|#39);/g, (_, e) => ({ amp: '&', lt: '<', gt: '>', quot: '"', '#39': "'" })[e])
const bytes = (s) => Buffer.byteLength(s)
function tones(src, lang) {
	const found = []
	let at = 0
	for (const m of web.highlight(src, lang).matchAll(/<i class="(\w)">([\s\S]*?)<\/i>|([^<]+)/g)) {
		const len = bytes(unesc(m[2] ?? m[3]))
		if (m[1]) found.push([at, at + len, m[1]])
		at += len
	}
	if (at !== bytes(src)) throw new Error(`Lost my place in ${lang}`)
	return found
}
const read = (path) => readFileSync(join(here, path), 'utf8')
const sources = [
	['rs', read('../src/spring.rs')],
	['rs', `let c = 'x'; let e = '\\n'; fn f<'a>(s: &'a str) -> u8 { b'q' } // 'tick\n/* block\n 'still */ let n = 0x1F_u8 + 1_000.5e-3 + 7.max(2);\nlet s = "a \\" b"; r#"raw"#; let x = 1.. 2; x1 + 12ab + 3e + 4.e5`],
	['toml', read('../../Cargo.toml')],
	['mjs', read('web-parity.mjs')],
	['json', '{ "name": "librarian", "relay": { "port": 7777, "ok" : true }, "sizes": [640, 1280.5, -3e4], "note": null, "x":"y\\"z" }'],
	['py', `def size(n: int) -> str:\n    """Doc."""\n    # a comment with 'quotes'\n    return f"{n:,} B" if n < 1_000 else None  # trailing\nx = 'it''s'; y = "né" + 'ü'\n`],
	['sql', `SELECT name, count(*) FROM nodes -- every one\nWHERE kind = 'file' AND size > 4e6;\n`],
	['html', `<!-- note\n over lines --><div class="a" data-x='1'>Text &amp; <br/> more</div><p>3 < 4</p>`],
	['sh', `#!/bin/sh\nset -e # stop\nfor f in "$@"; do echo "$f" 'done' \`date\`; done\n`],
	['css', `.a { color: #1b1b1d; margin: 0 4px 0.5em; /* note */ content: "x"; }`],
	['txt', 'plain words are 1 not coloured'],
]
for (const [lang, src] of sources) out.highlights.push({ lang, src, tones: tones(src, lang) })

function spans(html) {
	const found = []
	const on = []
	for (const m of html.matchAll(/<(\/?)(\w+)([^>]*)>|([^<]+)/g)) {
		if (m[4] != null) {
			const has = (tag) => on.some((t) => t.tag === tag)
			const link = on.find((t) => t.tag === 'a')?.href ?? null
			const span = { text: unesc(m[4]), bold: has('strong'), italic: has('em'), strike: has('s'), code: has('code'), link, image: has('span') }
			const last = found.at(-1)
			const plain = (s) => !s.code && !s.link && !s.image
			if (last && plain(last) && plain(span) && last.bold === span.bold && last.italic === span.italic && last.strike === span.strike) last.text += span.text
			else found.push(span)
		} else if (m[1]) on.pop()
		else on.push({ tag: m[2], href: m[2] === 'a' ? unesc(/href="([^"]*)"/.exec(m[3])[1]) : null })
	}
	return found
}
const lines = [
	'plain words',
	'Fly into **Lisbon** on the 12th, train to *Porto* on the 15th.',
	'Train seats, see [CP](https://www.cp.pt) and [the plan](plan.md) or [mail](mailto:a@b.co "title")',
	'`code with **stars** and _under_` then __bold__ and _em_ and ~~gone~~',
	'a * b * c and 2*3*4 and snake_case_name and _lead and trail_',
	'**bold with *em* inside** and *em with **bold** inside*',
	'see https://example.com/a_b?c=1, then (https://x.org/y). Not ahttps://no.pe',
	'![a picture](pic.png) and ![](x.jpg) and [![in a link](p.png)](https://a.b)',
	'an < b & c > d "quoted" it\'s',
	'*one* *two* **three****four** ***five***',
	'[empty]() and [broken](no end and `unclosed and **unclosed',
	'_a_ _b_c_ __d__ e_f_g *h*i* ~~j~~ ~k~',
	'tick `a` tock `b` `` and ``double``',
	'**[bold link](https://a.b)** and *`em code`* and ~~[gone](https://c.d)~~',
	'ünïcødé **wörds** — and *émphasis*, 日本語 **太字**',
	'[`code`](https://a.b) and [![pic](p.png)](https://c.d) and [not web ![x](y.png)](z.md)',
	'',
]
for (const text of lines) out.inlines.push({ text, spans: spans(web.inline(text)) })

const sheets = [
	read('../../../fixtures/storage-costs.csv'),
	'a,b,c\n1,"x, y",3\n4,"say ""hi""",6\n',
	'name;amount;note\r\nrent;1.200,50;"two\nlines"\r\n\r\nfood;-3,5%;\r\n',
	'a\tb\n1\t2\n\n3\t\n',
	'one|two\n-1|x\n2.5|y',
	'just one cell',
	'',
	'h1,h2,h3\n10,,x\n,20 %,\n3 000,4,5\n',
	'"quoted first",2\n"",3\n',
]
for (const text of sheets) {
	const { rows, more } = web.parseCSV(text, 6)
	const numeric = [...web.grid(rows).matchAll(/<th( class="(\w+)")?>/g)].filter((m) => m[2] !== 'rn').map((m) => m[2] === 'num')
	out.tables.push({ text, rows, more, numeric: rows.length ? numeric : [] })
}
for (const peek of ['short', 'x'.repeat(699) + '\ny', 'x'.repeat(300) + '\n' + 'y'.repeat(420), 'x'.repeat(100) + '\n' + 'y'.repeat(620), 'é'.repeat(350) + '\n' + 'z'.repeat(360)]) out.wholes.push({ peek, whole: web.whole(peek) })

writeFileSync(join(here, 'web-parity.json'), JSON.stringify(out))
console.log(Object.entries(out).map(([name, list]) => `${name} ${list.length}`).join(', '))
