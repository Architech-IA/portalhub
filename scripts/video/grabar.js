// Graba las tomas del video de una demo. Recibe por stdin líneas JSON {pasos:[...]}; tras cada paso guarda una captura en alta
// calidad (<dir>/t<N>.jpg) y anota dónde se hizo clic y qué bloques se pueden destacar. Con {"fin":true} guarda tomas.json y termina.
// Solo habla con el host de la demo y con las tipografías de Google (para que se vea como en un navegador normal).
const { chromium } = require('/root/pw/node_modules/playwright-core')
const fs = require('fs'), path = require('path')
const [, , base, dir] = process.argv
const RUTA = '/root/.cache/ms-playwright'
const EXE = RUTA + '/' + fs.readdirSync(RUTA).filter(d => d.startsWith('chromium-')).sort().pop() + '/chrome-linux64/chrome'
const VW = 1280, VH = 720

;(async () => {
  fs.mkdirSync(dir, { recursive: true })
  const host = new URL(base).host
  const b = await chromium.launch({ headless: true, executablePath: EXE, args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu'] })
  const ctx = await b.newContext({ viewport: { width: VW, height: VH }, deviceScaleFactor: 2, locale: 'es-CO', timezoneId: 'America/Bogota', serviceWorkers: 'block' })
  await ctx.route('**/*', r => { const u = r.request().url(); let h = ''; try { h = new URL(u).host } catch { /* data: */ } return h === host || h === "fonts.googleapis.com" || h === "fonts.gstatic.com" || u.startsWith("https://portal.architechia.co/api/publico/fuentes/") || u.startsWith('data:') || u.startsWith('blob:') ? r.continue() : r.abort() })
  const page = await ctx.newPage()
  page.setDefaultTimeout(8000)
  page.on('dialog', d => d.accept().catch(() => {}))
  const tomas = []

  async function toma(accion) {
    const id = tomas.length + 1
    await page.screenshot({ path: path.join(dir, `t${id}.jpg`), type: 'jpeg', quality: 88 })
    const bloques = await page.evaluate(([W, H]) => {
      const out = []
      for (const e of document.querySelectorAll('h1,h2,h3,table,form,section,article,aside,canvas,svg,dialog,[role=dialog],[class*=card],[class*=kpi],[class*=panel],[class*=chart],[class*=modal],main > div > div')) {
        const r = e.getBoundingClientRect(), x = Math.max(0, r.left), y = Math.max(0, r.top), w = Math.min(W, r.right) - x, h = Math.min(H, r.bottom) - y
        if (w < 60 || h < 18 || w * h < 6000 || w * h > W * H * .8 || w * h < r.width * r.height * .6 || getComputedStyle(e).visibility === 'hidden') continue
        // Lo que quedó detrás de una ventana abierta no se puede destacar
        const arriba = document.elementFromPoint(x + w / 2, y + h / 2)
        if (arriba && arriba !== e && !e.contains(arriba) && !arriba.contains(e)) continue
        if (out.some(o => Math.abs(o.x - x) + Math.abs(o.y - y) + Math.abs(o.w - w) + Math.abs(o.h - h) < 40)) continue
        out.push({ x, y, w, h, texto: (e.innerText || e.getAttribute('aria-label') || e.tagName.toLowerCase()).replace(/\s+/g, ' ').trim().slice(0, 60) })
        if (out.length >= 16) break
      }
      return out
    }, [VW, VH]).catch(() => [])
    tomas.push({ id, accion, url: page.url().replace(base, '') || '/', bloques })
    return id
  }
  const marcar = async loc => { const r = await loc.boundingBox(); return r && { x: r.x, y: r.y, w: r.width, h: r.height } }

  async function paso(p) {
    const loc = p.selector ? page.locator(String(p.selector)).first() : null
    let zona = null
    if (loc) {
      let r = await marcar(loc)
      if (r && (r.y < 0 || r.y + Math.min(r.h, 40) > VH)) { await loc.scrollIntoViewIfNeeded(); await page.waitForTimeout(500); await toma('desplazar') }
      zona = await marcar(loc)
    }
    const antes = tomas[tomas.length - 1]
    const nombre = loc ? await loc.evaluate(e => (e.innerText || e.getAttribute('aria-label') || e.placeholder || e.name || '').replace(/\s+/g, ' ').trim().slice(0, 50)).catch(() => '') : ''
    if (p.accion === 'ir') await page.goto(base + (String(p.ruta || '/').startsWith('/') ? p.ruta : '/'), { waitUntil: 'domcontentloaded', timeout: 30000 })
    else if (p.accion === 'clic') await loc.click()
    else if (p.accion === 'escribir') await loc.fill(String(p.valor ?? ''))
    else if (p.accion === 'seleccionar') await loc.selectOption(String(p.valor ?? ''))
    else if (p.accion === 'bajar') { await page.mouse.move(VW / 2, VH / 2); await page.mouse.wheel(0, 450) }
    else if (p.accion === 'subir') { await page.mouse.move(VW / 2, VH / 2); await page.mouse.wheel(0, -450) }
    else throw new Error('paso desconocido')
    await page.waitForLoadState('networkidle', { timeout: 4000 }).catch(() => {})
    await page.waitForTimeout(900)
    const id = await toma(`${p.accion} ${p.ruta || (nombre ? `«${nombre}»` : '')}`.trim())
    if (antes && zona) { antes.clic = zona; antes.sigue = id }
  }

  async function marca() {
    return page.evaluate(async () => {
      const hex = c => { const m = (c.match(/[\d.]+/g) || []).map(Number); return m.length < 3 || (m.length > 3 && m[3] < .6) || !/^rgb/.test(c) ? null : '#' + m.slice(0, 3).map(v => Math.round(v).toString(16).padStart(2, '0')).join('') }
      let fondo = null
      for (const s of ['main', 'body', 'html']) { const e = document.querySelector(s); fondo ??= e && hex(getComputedStyle(e).backgroundColor) }
      const n = {}
      for (const e of document.querySelectorAll('button,a,[class*=btn],[class*=active]')) { const c = hex(getComputedStyle(e).backgroundColor); if (!c) continue; const v = [1, 3, 5].map(i => parseInt(c.slice(i, i + 2), 16)); if (Math.max(...v) - Math.min(...v) > 60) n[c] = (n[c] || 0) + 1 }
      const datos = async u => { const r = await fetch(u); const bl = await r.blob(); if (!r.ok || !/^image\//.test(bl.type)) return null; return new Promise(k => { const f = new FileReader(); f.onload = () => k(f.result); f.readAsDataURL(bl) }) }
      let logo = null
      for (const u of [document.querySelector('link[rel~=icon]')?.href, document.querySelector('header img,aside img,nav img,[class*=logo] img,img[class*=logo]')?.src]) { if (u && !logo) logo = await datos(u).catch(() => null) }
      return { fondo: fondo || '#ffffff', acentos: Object.entries(n).sort((a, z) => z[1] - a[1]).slice(0, 4).map(x => x[0]), logo, titulo: document.title }
    })
  }

  for await (const linea of require('readline').createInterface({ input: process.stdin })) {
    const orden = JSON.parse(linea)
    if (orden.fin) {
      const m = await marca().catch(() => ({ fondo: '#ffffff', acentos: [], logo: null, titulo: '' }))
      fs.writeFileSync(path.join(dir, 'tomas.json'), JSON.stringify({ marca: m, tomas }))
      process.stdout.write(JSON.stringify({ ok: true }) + '\n')
      break
    }
    const resultados = [], desde = tomas.length
    for (const p of orden.pasos || []) {
      try { await paso(p); resultados.push(`✓ ${p.accion} ${p.ruta || p.selector || ''}`.trim()) }
      catch (e) { resultados.push(`✗ ${p.accion} ${p.ruta || p.selector || ''} — ${String((e && e.message) || e).split('\n')[0].slice(0, 200)}`); break }
    }
    let vista = { elementos: [], texto: '' }, foto = ''
    try {
      vista = await page.evaluate(() => {
        document.querySelectorAll('[data-pv]').forEach(e => e.removeAttribute('data-pv'))
        const base = "a[href],button,input,select,textarea,[role=button],[role=tab],[onclick]"
        // También lo que se ve como un botón (cursor de mano) aunque no esté marcado como tal
        const mano = e => getComputedStyle(e).cursor === "pointer" && !e.closest(base) && e.parentElement && getComputedStyle(e.parentElement).cursor !== "pointer"
        const els = [...document.querySelectorAll("body *")].filter(e => e.matches(base) || mano(e)).filter(e => { const r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && getComputedStyle(e).visibility !== 'hidden' }).slice(0, 70)
        return {
          elementos: els.map((e, i) => { e.setAttribute('data-pv', i); const t = (e.innerText || e.getAttribute('aria-label') || e.placeholder || e.name || '').replace(/\s+/g, ' ').trim().slice(0, 50); const ops = e.tagName === 'SELECT' ? ' opciones: ' + [...e.options].map(o => o.value).slice(0, 8).join('|') : ''; return `[data-pv="${i}"] ${e.tagName.toLowerCase()}${e.type ? ':' + e.type : ''} «${t}»${ops}` }),
          texto: document.body.innerText.replace(/\n{2,}/g, '\n').slice(0, 2000),
        }
      })
      foto = (await page.screenshot({ type: 'jpeg', quality: 60, scale: 'css' })).toString('base64')
    } catch (e) { resultados.push('✗ no se pudo leer la página: ' + String(e.message).slice(0, 120)) }
    const nuevas = tomas.slice(desde).map(t => `Toma ${t.id} (${t.url}, ${t.accion}). Bloques: ${t.bloques.map((x, i) => `${i}=«${x.texto}»`).join(' ') || 'ninguno'}`)
    process.stdout.write(JSON.stringify({ resultados, url: page.url().replace(base, '') || '/', ...vista, tomas: nuevas, foto }) + '\n')
  }
  await b.close()
})().catch(e => { console.error(String((e && e.message) || e).split('\n')[0]); process.exit(1) })
