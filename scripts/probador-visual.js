// Navegador persistente para el probador visual. Recibe por stdin una línea JSON {pasos:[...]} y responde una línea JSON
// con el resultado, los elementos visibles (cada uno con su selector) y una captura. Solo habla con el host de la demo.
const { chromium } = require('/root/pw/node_modules/playwright-core')
const fs = require('fs')
const base = process.argv[2]
const RUTA = '/root/.cache/ms-playwright'
const EXE = RUTA + '/' + fs.readdirSync(RUTA).filter(d => d.startsWith('chromium-')).sort().pop() + '/chrome-linux64/chrome'

;(async () => {
  const host = new URL(base).host
  const b = await chromium.launch({ headless: true, executablePath: EXE, args: ['--no-sandbox', '--disable-dev-shm-usage', '--disable-gpu'] })
  const ctx = await b.newContext({ viewport: { width: 1280, height: 800 }, locale: 'es-CO', serviceWorkers: 'block' })
  await ctx.route('**/*', r => { const u = r.request().url(); let h = ''; try { h = new URL(u).host } catch { /* data: */ } return h === host || h === "fonts.googleapis.com" || h === "fonts.gstatic.com" || u.startsWith("https://portal.architechia.co/api/publico/fuentes/") || u.startsWith('data:') ? r.continue() : r.abort() })
  const page = await ctx.newPage()
  page.setDefaultTimeout(8000)
  page.on('dialog', d => d.accept().catch(() => {}))
  let consola = []
  page.on('console', m => { if (m.type() === 'error') consola.push(m.text().slice(0, 160)) })
  page.on('pageerror', e => consola.push('Error de la página: ' + String((e && e.message) || e).slice(0, 160)))
  const rl = require('readline').createInterface({ input: process.stdin })
  for await (const linea of rl) {
    const resultados = []
    for (const p of JSON.parse(linea).pasos || []) {
      let detalle = 'ok', ok = true
      try {
        if (p.accion === 'ir') await page.goto(base + (String(p.ruta || '/').startsWith('/') ? p.ruta : '/'), { waitUntil: 'domcontentloaded', timeout: 30000 })
        else if (p.accion === 'clic') await page.click(String(p.selector))
        else if (p.accion === 'escribir') await page.fill(String(p.selector), String(p.valor ?? ''))
        else if (p.accion === 'seleccionar') await page.selectOption(String(p.selector), String(p.valor ?? ''))
        else if (p.accion === 'movil') await page.setViewportSize({ width: 390, height: 780 })
        else if (p.accion === 'escritorio') await page.setViewportSize({ width: 1280, height: 800 })
        else if (p.accion === 'bajar') await page.mouse.wheel(0, 650)
        else throw new Error('paso desconocido')
        await page.waitForTimeout(700)
      } catch (e) { ok = false; detalle = String((e && e.message) || e).split('\n')[0].slice(0, 200) }
      resultados.push(`${ok ? '✓' : '✗'} ${p.accion} ${p.ruta || p.selector || ''} ${ok ? '' : '— ' + detalle}`.trim())
      if (!ok) break
    }
    let vista = { elementos: [], texto: '', desborde: false }, foto = ''
    try {
      vista = await page.evaluate(() => {
        document.querySelectorAll('[data-pv]').forEach(e => e.removeAttribute('data-pv'))
        const els = [...document.querySelectorAll('a[href],button,input,select,textarea,[role=button],[role=tab],[onclick]')].filter(e => { const r = e.getBoundingClientRect(); return r.width > 1 && r.height > 1 && getComputedStyle(e).visibility !== 'hidden' }).slice(0, 70)
        return {
          elementos: els.map((e, i) => { e.setAttribute('data-pv', i); const t = (e.innerText || e.getAttribute('aria-label') || e.placeholder || e.name || e.value || '').replace(/\s+/g, ' ').trim().slice(0, 50); const ops = e.tagName === 'SELECT' ? ' opciones: ' + [...e.options].map(o => o.value).slice(0, 8).join('|') : ''; return `[data-pv="${i}"] ${e.tagName.toLowerCase()}${e.type ? ':' + e.type : ''} «${t}»${ops}` }),
          texto: document.body.innerText.replace(/\n{2,}/g, '\n').slice(0, 2500),
          desborde: document.documentElement.scrollWidth > window.innerWidth + 2,
        }
      })
      foto = (await page.screenshot({ type: 'jpeg', quality: 55 })).toString('base64')
    } catch (e) { resultados.push('✗ no se pudo leer la página: ' + String(e.message).slice(0, 120)) }
    process.stdout.write(JSON.stringify({ resultados, url: page.url().replace(base, '') || '/', ...vista, foto, consola: consola.slice(0, 6) }) + '\n')
    consola = []
  }
  await b.close()
})().catch(e => { console.error(String((e && e.message) || e).split('\n')[0]); process.exit(1) })
