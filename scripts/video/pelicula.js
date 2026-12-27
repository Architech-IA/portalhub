// Película de la demo: dibuja cada cuadro en un canvas a partir del guion y lo codifica a MP4 dentro del navegador.
const FPS = 30, SW = 1280, SH = 720
const FORMATOS = {
  horizontal: { W: 1920, H: 1080, v: [260, 236, 1400, 787.5], ty: 112, ts: 64, tl: 1, ss: 31, sl: 1, m: 1640, g: 92 },
  vertical: { W: 1080, H: 1920, v: [48, 480, 984, 1260], ty: 180, ts: 74, tl: 3, ss: 36, sl: 2, m: 960, g: 88 },
  cuadrado: { W: 1080, H: 1080, v: [54, 262, 972, 740], ty: 92, ts: 54, tl: 2, ss: 28, sl: 1, m: 980, g: 76 },
}
const cl = (x, a = 0, b = 1) => Math.min(b, Math.max(a, x)), eo = x => 1 - (1 - cl(x)) ** 3, eio = x => { x = cl(x); return x < .5 ? 4 * x ** 3 : 1 - (-2 * x + 2) ** 3 / 2 }
let FT = '', FC = '' // familias de la demo para títulos y textos
const F = 'Inter,"Liberation Sans",sans-serif'
const cv = document.createElement('canvas'), g = cv.getContext('2d', { alpha: false })
let G, L, W, H, DUR, C, IMG = {}, LOGO, ESC = [], INI, FIN, AAC

// ── Color ──
const rgb = h => [1, 3, 5].map(i => parseInt(h.slice(i, i + 2), 16)), hx = v => '#' + v.map(x => Math.round(cl(x, 0, 255)).toString(16).padStart(2, '0')).join('')
const mez = (a, b, t) => { const x = rgb(a), y = rgb(b); return hx(x.map((v, i) => v + (y[i] - v) * t)) }, conA = (h, a) => `rgba(${rgb(h).join(',')},${a})`
const lum = h => { const [r, gg, b] = rgb(h).map(v => { v /= 255; return v <= .03928 ? v / 12.92 : ((v + .055) / 1.055) ** 2.4 }); return .2126 * r + .7152 * gg + .0722 * b }
const contraste = (a, b) => { const [x, y] = [lum(a), lum(b)].sort((m, n) => n - m); return (x + .05) / (y + .05) }
function paleta(oscuro, acento) {
  const fondo = oscuro ? mez('#07080a', acento, .035) : mez('#f7f8fa', acento, .03), tinta = oscuro ? '#f4f5f7' : '#12151b'
  let ac = acento
  for (let i = 0; i < 12 && contraste(ac, fondo) < 3.2; i++) ac = mez(ac, oscuro ? '#ffffff' : '#000000', .12)
  return { oscuro, fondo, tinta, suave: mez(tinta, fondo, .36), ac, sobre: contraste('#ffffff', ac) >= 3.4 ? '#ffffff' : '#0b0d10' }
}

// ── Texto ──
const fuente = (s, w) => { g.font = `${w} ${s}px ${w > 500 ? FT : FC}${F}`; g.letterSpacing = w > 500 ? -s * .02 + 'px' : '0px' }
function partir(t, s, w, ancho) { fuente(s, w); const o = []; let l = ''; for (const p of String(t).split(/\s+/).filter(Boolean)) { const n = l ? l + ' ' + p : p; if (l && g.measureText(n).width > ancho) { o.push(l); l = p } else l = n } if (l) o.push(l); return o }
function ajustar(t, s, w, ancho, max) { let l = partir(t, s, w, ancho); while (s > 20 && (l.length > max || l.some(x => (fuente(s, w), g.measureText(x).width > ancho)))) { s -= 2; l = partir(t, s, w, ancho) } return { s, w, l, alto: l.length * s * 1.16 } }
/** Título palabra por palabra; `y` es la línea base de la primera línea. */
function palabras(a, y, t0, t, col, acento) {
  let n = 0
  a.l.forEach((l, k) => {
    fuente(a.s, a.w); g.textAlign = 'left'
    const ps = l.split(' '), sp = g.measureText(' ').width, an = ps.map(p => g.measureText(p).width)
    let x = W / 2 - (an.reduce((p, q) => p + q, 0) + sp * (ps.length - 1)) / 2
    ps.forEach((p, i) => { const e = eo((t - t0 - n++ * .055) / .45), o = g.globalAlpha; g.globalAlpha = o * e; g.fillStyle = acento ?? col; g.fillText(p, x, y + k * a.s * 1.16 + (1 - e) * a.s * .28); g.globalAlpha = o; x += an[i] + sp })
  })
}
function lineas(a, y, col) { fuente(a.s, a.w); g.textAlign = 'center'; g.fillStyle = col; a.l.forEach((l, k) => g.fillText(l, W / 2, y + k * a.s * 1.3)) }

// ── Piezas ──
function fondo(t) {
  g.globalAlpha = 1; g.fillStyle = C.fondo; g.fillRect(0, 0, W, H)
  const r = Math.max(W, H) * .62, x = W / 2 + Math.sin(t * .35) * W * .14, d = g.createRadialGradient(x, -H * .06, 0, x, -H * .06, r)
  d.addColorStop(0, conA(C.ac, C.oscuro ? .2 : .16)); d.addColorStop(1, conA(C.ac, 0)); g.fillStyle = d; g.fillRect(0, 0, W, H)
}
function cursor(x, y, s) {
  g.save(); g.translate(x, y); g.scale(s, s); g.shadowColor = 'rgba(0,0,0,.45)'; g.shadowBlur = 10; g.shadowOffsetY = 3; g.beginPath()
  ;[[0, 0], [0, 27], [6.4, 21], [10.8, 31], [15.2, 29], [10.9, 19.3], [19.5, 19]].forEach((p, i) => i ? g.lineTo(...p) : g.moveTo(...p)); g.closePath()
  g.fillStyle = '#fff'; g.fill(); g.shadowColor = 'transparent'; g.lineWidth = 1.8; g.strokeStyle = '#0a0a0b'; g.stroke(); g.restore()
}
/** Encuadre (centro y ancho visibles, en píxeles de la pantalla) que muestra entera la zona `z`, o la pantalla completa. */
function encuadre(z) {
  const asp = L.v[2] / L.v[3], bw = Math.min(SW, SH * asp)
  if (!z) return [bw / 2, SH / 2, bw]
  const w = cl(Math.max(z.w * 1.22, z.h * 1.35 * asp), bw / 1.75, bw), h = w / asp
  return [cl(z.x + z.w / 2, w / 2, SW - w / 2), cl(z.y + z.h / 2, h / 2, SH - h / 2), w]
}
/** Estado de la escena en el segundo t: toma visible, cámara y cursor. */
function armarEscena(e) {
  const n = e.tomas.length, d = (e.b - e.a) / n
  e.pasos = e.tomas.map((t, i) => {
    const im = IMG[t.id], sig = e.tomas[i + 1], clic = im.clic && sig && im.sigue === sig.id ? im.clic : null
    return { id: t.id, a: i * d, b: (i + 1) * d, foco: t.foco, clic, cam: encuadre(t.foco ?? clic), camClic: clic ? encuadre(clic) : null }
  })
}
const mix = (a, b, e) => a.map((v, i) => v + (b[i] - v) * e)
function camara(e, t) {
  let c = encuadre(null)
  for (const p of e.pasos) {
    if (t < p.a) break
    const d = p.b - p.a, ini = p.a === 0 ? .55 : 0
    c = mix(c, p.cam, eio((t - p.a - ini) / Math.min(1.1, d * .45)))
    if (p.camClic && p.foco) c = mix(c, p.camClic, eio((t - p.a - d * .5) / Math.min(.9, d * .3)))
  }
  return c
}
function raton(e, t) {
  let m = [SW * .62, SH * .7]
  for (const p of e.pasos) {
    if (t < p.a) break
    const d = p.b - p.a, z = p.clic ?? p.foco
    if (!z) continue
    const fin = p.clic ? [z.x + Math.min(z.w * .5, 160), z.y + z.h * .55] : [z.x + z.w * .72, z.y + z.h * .62]
    m = mix(m, fin, eio((t - p.a - d * (p.clic ? .4 : .2)) / (d * .38)))
  }
  return m
}
function ventana(e, t, al, entra) {
  const [WX, WY, WW, WH] = L.v, [cx, cy, vw] = camara(e, t), vh = vw * WH / WW, x0 = cl(cx - vw / 2, 0, SW - vw), y0 = cl(cy - vh / 2, 0, SH - vh), k = WW / vw
  const ap = entra ? eo(t / .6) : 1, r = 22, P = (x, y) => [WX + (x - x0) * k, WY + (y - y0) * k]
  g.save(); g.globalAlpha = al * ap; g.translate(0, (1 - ap) * 70)
  g.shadowColor = C.oscuro ? 'rgba(0,0,0,.8)' : 'rgba(20,28,45,.28)'; g.shadowBlur = 70; g.shadowOffsetY = 28; g.fillStyle = C.fondo; g.beginPath(); g.roundRect(WX, WY, WW, WH, r); g.fill(); g.shadowColor = 'transparent'
  g.save(); g.beginPath(); g.roundRect(WX, WY, WW, WH, r); g.clip()
  let i = 0; while (i + 1 < e.pasos.length && t >= e.pasos[i + 1].a) i++
  const p = e.pasos[i], ba = g.globalAlpha, pinta = id => { const m = IMG[id].im, q = m.width / SW; g.drawImage(m, x0 * q, y0 * q, vw * q, vh * q, WX, WY, WW, WH) }
  const f = i ? cl((t - p.a) / .22) : 1
  if (f < 1) pinta(e.pasos[i - 1].id)
  g.globalAlpha = ba * f; pinta(p.id); g.globalAlpha = ba
  const d = p.b - p.a, u = t - p.a - Math.min(.9, d * .35), hasta = p.clic ? p.a + d * .62 : p.b
  if (p.foco && u > 0 && t < hasta) {
    const [x, y] = P(p.foco.x, p.foco.y); g.globalAlpha = ba * eo(u / .25) * eo((hasta - t) / .2) * (.75 + .25 * Math.cos(u * 6)); g.strokeStyle = C.ac; g.lineWidth = 5; g.shadowColor = C.ac; g.shadowBlur = C.oscuro ? 26 : 14
    g.beginPath(); g.roundRect(x - 6, y - 6, p.foco.w * k + 12, p.foco.h * k + 12, 12); g.stroke(); g.shadowColor = 'transparent'; g.globalAlpha = ba
  }
  const [mx, my] = P(...raton(e, t)); let pres = 1
  for (const q of e.pasos) if (q.clic) { const v = t - (q.a + (q.b - q.a) * .86); if (v >= 0 && v < .45) { g.globalAlpha = ba * (1 - v / .45); g.strokeStyle = C.ac; g.lineWidth = 5; g.beginPath(); g.arc(mx, my, 10 + v * 110, 0, 7); g.stroke(); g.globalAlpha = ba } if (Math.abs(v) < .1) pres = .85 }
  cursor(mx, my, 1.45 * pres); g.restore()
  g.lineWidth = 1.5; g.strokeStyle = conA(C.tinta, .16); g.beginPath(); g.roundRect(WX, WY, WW, WH, r); g.stroke(); g.restore()
}
function marcaEn(y, s, al) {
  g.globalAlpha = al; let q = s * .72; fuente(q, 600)
  const tope = L.m - s * 1.3; while (g.measureText(G.marca).width > tope && q > 20) fuente(q -= 2, 600)
  const w = g.measureText(G.marca).width, x = W / 2 - (s * 1.3 + w) / 2
  if (LOGO) { g.save(); g.beginPath(); g.roundRect(x, y - s / 2, s, s, s * .22); g.clip(); const k = Math.min(s / LOGO.width, s / LOGO.height); g.drawImage(LOGO, x + (s - LOGO.width * k) / 2, y - LOGO.height * k / 2, LOGO.width * k, LOGO.height * k); g.restore() }
  else { g.fillStyle = C.ac; g.beginPath(); g.roundRect(x, y - s / 2, s, s, s * .24); g.fill(); g.fillStyle = C.sobre; g.textAlign = 'center'; fuente(s * .56, 600); g.fillText(G.marca.trim()[0].toUpperCase(), x + s / 2, y + s * .2); fuente(q, 600) }
  g.fillStyle = C.tinta; g.textAlign = 'left'; g.fillText(G.marca, x + s * 1.3, y + q * .35); g.globalAlpha = 1
}

function dibujar(T) {
  fondo(T)
  if (T < INI) {
    const m = INI * .54, o = 1 - eio((T - INI + .35) / .35)
    if (T < m) {
      g.globalAlpha = o * (1 - eio((T - m + .3) / .3))
      const a = ajustar(G.gancho[0], L.g, 600, L.m, 3), b = G.gancho[1] ? ajustar(G.gancho[1], L.g, 600, L.m, 3) : null, y = H / 2 - (a.alto + (b?.alto ?? 0)) / 2 + a.s * .85
      palabras(a, y, .1, T, C.tinta); if (b) palabras(b, y + a.alto + L.g * .12, .35, T, C.tinta, C.ac)
    } else { const t = T - m, e = eo(t / .5), l = ajustar(G.lema, L.g * .62, 500, L.m, 3); marcaEn(H / 2 - 70, 130 * (.85 + .15 * e), o * e); g.globalAlpha = o; palabras(l, H / 2 + 90, .25, t, C.suave) }
    g.globalAlpha = 1
  }
  ESC.forEach((e, i) => {
    if (T < e.a || T >= e.b) return
    const t = T - e.a, ult = i === ESC.length - 1, out = ult ? 1 - eio((T - e.b + .35) / .35) : 1
    ventana(e, t, out, i === 0)
    if (i && t < .22) { const p = ESC[i - 1]; g.globalAlpha = 1; ventana(p, p.b - p.a - .001, 1 - eio(t / .22), false) }
    const to = 1 - eio((T - e.b + .25) / .25), h = ajustar(e.titulo, L.ts, 600, L.m, L.tl), s = ajustar(e.subtitulo, L.ss, 400, L.m, L.sl)
    g.globalAlpha = to; palabras(h, L.ty, .05, t, C.tinta); g.globalAlpha = to * eo((t - .4) / .5); lineas(s, L.ty + h.alto - h.s * 1.16 + h.s * .4 + s.s * 1.15, C.suave)
    if (G.etiqueta) { g.globalAlpha = out * .85; fuente(19, 400); g.textAlign = 'right'; g.fillStyle = C.suave; g.fillText(G.etiqueta, W - 40, H - 22) }
    ESC.forEach((_, j) => { g.fillStyle = j === i ? C.ac : conA(C.tinta, .2); g.globalAlpha = out; g.beginPath(); g.roundRect(W / 2 - ESC.length * 23 + j * 46 + 5, H - 32, 36, 5, 3); g.fill() }); g.globalAlpha = 1
  })
  if (T >= FIN) {
    const t = T - FIN, a = ajustar(G.cierre, L.g * .95, 600, L.m, 3), y0 = H / 2 - 60 - a.alto / 2
    marcaEn(y0 - 90, 116, eo(t / .5)); palabras(a, y0 + 70 + a.s * .5, .25, t, C.tinta)
    const y = y0 + 70 + a.s * .5 + a.alto + 50, q = ajustar(G.boton, 36, 600, L.m - 160, 1), w = (fuente(q.s, 600), g.measureText(q.l[0] ?? '').width) + 110, p = 1 + .012 * Math.sin(t * 5)
    g.globalAlpha = eo((t - .8) / .5); g.save(); g.translate(W / 2, y); g.scale(p, p); g.shadowColor = conA(C.ac, .45); g.shadowBlur = 44; g.fillStyle = C.ac; g.beginPath(); g.roundRect(-w / 2, -44, w, 88, 24); g.fill(); g.restore()
    fuente(q.s, 600); g.textAlign = 'center'; g.fillStyle = C.sobre; g.fillText(q.l[0] ?? '', W / 2, y + q.s * .35)
    if (G.firma) { g.globalAlpha = eo((t - 1.2) / .5); fuente(30, 500); g.fillStyle = C.suave; g.fillText(G.firma, W / 2, y + 140) } g.globalAlpha = 1
  }
  const n = T < .25 ? 1 - T / .25 : T > DUR - .4 ? (T - DUR + .4) / .4 : 0
  if (n) { g.globalAlpha = cl(n); g.fillStyle = C.fondo; g.fillRect(0, 0, W, H); g.globalAlpha = 1 }
}

// ── MP4 mínimo (índice al inicio, video y audio intercalados) ──
const u8 = (...a) => new Uint8Array(a.flatMap(x => typeof x === 'string' ? [...x].map(c => c.charCodeAt(0)) : x instanceof Uint8Array ? [...x] : [x])), n4 = n => [n >>> 24 & 255, n >>> 16 & 255, n >>> 8 & 255, n & 255], n2 = n => [n >> 8 & 255, n & 255]
const une = l => { const o = new Uint8Array(l.reduce((s, x) => s + x.length, 0)); let p = 0; for (const x of l) { o.set(x, p); p += x.length } return o }
const box = (t, ...c) => { const b = une(c.map(x => x instanceof Uint8Array ? x : Uint8Array.from(x))); return une([Uint8Array.from(n4(b.length + 8)), u8(t), b]) }, full = (t, fl, ...c) => box(t, n4(fl), ...c)
const MX = [1, 0, 0, 0, 1, 0, 0, 0, 0x4000].flatMap((v, i) => i === 8 ? n4(0x40000000) : n4(v ? 0x10000 : 0)), z = n => Array(n).fill(0)
function mp4(V, A, vd, ad) {
  const ftyp = box('ftyp', u8('isom'), n4(512), u8('isomiso2avc1mp41'))
  const trak = (id, au, ts, S, delta, entry, off) => {
    const du = S.length * delta, md = Math.round(du / ts * 1000), ks = S.map((s, i) => s.key ? i + 1 : 0).filter(Boolean)
    return box('trak', full('tkhd', 3, n4(0), n4(0), n4(id), n4(0), n4(md), n4(0), n4(0), n2(0), n2(0), n2(au ? 256 : 0), n2(0), MX, n4(au ? 0 : W << 16), n4(au ? 0 : H << 16)),
      box('mdia', full('mdhd', 0, n4(0), n4(0), n4(ts), n4(du), n2(0x55c4), n2(0)), full('hdlr', 0, n4(0), u8(au ? 'soun' : 'vide'), n4(0), n4(0), n4(0), u8('h', 0)),
        box('minf', au ? full('smhd', 0, n4(0)) : full('vmhd', 1, n4(0), n4(0)), box('dinf', full('dref', 0, n4(1), full('url ', 1))),
          box('stbl', full('stsd', 0, n4(1), entry), full('stts', 0, n4(1), n4(S.length), n4(delta)), ...(au ? [] : [full('stss', 0, n4(ks.length), ks.flatMap(n4))]), full('stsc', 0, n4(1), n4(1), n4(1), n4(1)), full('stsz', 0, n4(0), n4(S.length), S.flatMap(s => n4(s.d.length))), full('stco', 0, n4(S.length), off.flatMap(n4))))))
  }
  const ve = box('avc1', z(6), n2(1), z(16), n2(W), n2(H), n4(0x480000), n4(0x480000), n4(0), n2(1), z(32), n2(24), n2(65535), box('avcC', vd), box('colr', u8('nclx'), n2(1), n2(1), n2(1), [0]))
  let ae = null
  if (A.length) { const dsi = [5, ad.length, ...ad], dcd = [4, 13 + dsi.length, 0x40, 0x15, 0, 0, 0, ...n4(128000), ...n4(128000), ...dsi], es = [3, 3 + dcd.length + 3, 0, 1, 0, ...dcd, 6, 1, 2]; ae = box('mp4a', z(6), n2(1), z(8), n2(2), n2(16), z(4), n2(48000), n2(0), full('esds', 0, es)) }
  const all = [...V.map((s, i) => ({ s, t: i / FPS, v: 1 })), ...A.map((s, i) => ({ s, t: i * 1024 / 48000, v: 0 }))].sort((a, b) => a.t - b.t)
  const mk = base => { let p = base; const vo = [], ao = []; for (const x of all) { (x.v ? vo : ao).push(p); p += x.s.d.length } return box('moov', full('mvhd', 0, n4(0), n4(0), n4(1000), n4(DUR * 1000), n4(0x10000), n2(0x100), z(10), MX, z(24), n4(3)), trak(1, 0, FPS * 1000, V, 1000, ve, vo), ...(ae ? [trak(2, 1, 48000, A, 1024, ae, ao)] : [])) }
  const len = mk(0).length, data = une(all.map(x => x.s.d))
  return une([ftyp, mk(ftyp.length + len + 8), Uint8Array.from(n4(data.length + 8)), u8('mdat'), data])
}

async function cargar({ guion, marca, tomas, letras = [] }) {
  G = guion; L = FORMATOS[G.formato] ?? FORMATOS.horizontal; W = cv.width = L.W; H = cv.height = L.H; DUR = G.duracion; g.imageSmoothingQuality = 'high'
  C = paleta(G.oscuro, G.acento)
  for (const [w, f] of [[400, 'inter-400'], [500, 'inter-400'], [600, 'inter-600']]) { const x = new FontFace('Inter', `url(/${f}.woff2)`, { weight: String(w) }); await x.load(); document.fonts.add(x) }
  for (const l of letras) try { const x = new FontFace('Demo-' + l.rol, `url(/t/${l.n})`, { weight: l.peso }); await x.load(); document.fonts.add(x); if (l.rol === 'titulo') FT = 'Demo-titulo,'; else FC = 'Demo-cuerpo,' } catch { /* se queda con Inter */ }
  const usadas = new Set(G.escenas.flatMap(e => e.tomas.map(t => t.id)))
  await Promise.all(tomas.filter(t => usadas.has(t.id)).map(async t => { IMG[t.id] = { ...t, im: await createImageBitmap(await (await fetch(`/t/t${t.id}.jpg`)).blob()) } }))
  if (marca.logo) { const i = new Image(); i.src = marca.logo; try { await i.decode(); const k = document.createElement('canvas'), q = 400 / Math.max(i.width || 400, i.height || 400); k.width = (i.width || 400) * q; k.height = (i.height || 400) * q; k.getContext('2d').drawImage(i, 0, 0, k.width, k.height); LOGO = k } catch { LOGO = null } }
  INI = cl(DUR * .12, 2.6, 4.2); FIN = DUR - cl(DUR * .13, 3, 4.6)
  const pesos = G.escenas.map(e => 1 + .75 * (e.tomas.length - 1)), tot = pesos.reduce((a, b) => a + b, 0); let a = INI
  ESC = G.escenas.map((e, i) => { const b = i === pesos.length - 1 ? FIN : a + (FIN - INI) * pesos[i] / tot, r = { ...e, a, b }; a = b; armarEscena(r); return r })
  if (G.musica !== 'ninguna') { const d = new Uint8Array(await (await fetch(`/musica/${G.musica}-${DUR}.aacf`)).arrayBuffer()), n = p => d[p] << 8 | d[p + 1]; let p = 0; const l = []; while (p + 2 <= d.length) { const k = n(p); l.push(d.slice(p + 2, p + 2 + k)); p += 2 + k } AAC = { ad: l[0], A: l.slice(1).map(x => ({ d: x })) } }
}
const momentoPortada = () => ESC[0].a + Math.min(1.6, (ESC[0].b - ESC[0].a) * .6)
const cuadro = T => { dibujar(T); return cv.toDataURL('image/jpeg', .88) }
async function filmar() {
  const V = []; let vd, er; const N = DUR * FPS
  const ve = new VideoEncoder({ output: (k, m) => { const d = new Uint8Array(k.byteLength); k.copyTo(d); V.push({ d, key: k.type === 'key' }); const x = m?.decoderConfig?.description; if (x && !vd) vd = new Uint8Array(x.slice ? x.slice(0) : x) }, error: e => er = e })
  ve.configure({ codec: 'avc1.640028', width: W, height: H, framerate: FPS, bitrate: 4e6, avc: { format: 'avc' } })
  for (let i = 0; i < N; i++) {
    dibujar(i / FPS); const f = new VideoFrame(cv, { timestamp: Math.round(i * 1e6 / FPS) }); ve.encode(f, { keyFrame: i % 60 === 0 }); f.close()
    while (ve.encodeQueueSize > 4) await new Promise(r => setTimeout(r, 2))
    if (er) throw er
    if (i % 45 === 0) await avance(Math.round(i / N * 100))
  }
  await ve.flush(); if (er) throw er
  const A = AAC?.A ?? [], out = mp4(V, A, vd, AAC?.ad)
  for (let i = 0; i < out.length; i += 786432) { let s = ''; const t = out.subarray(i, i + 786432); for (let j = 0; j < t.length; j += 32768) s += String.fromCharCode(...t.subarray(j, j + 32768)); await trozo(btoa(s)) }
  return { cuadros: V.length, audio: A.length, bytes: out.length }
}
