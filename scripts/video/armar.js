// Arma el MP4 (H.264 + AAC) a partir del guion y las tomas: node armar.js <dir> → <dir>/video.mp4 y <dir>/portada.jpg.
// Escribe «PROGRESO n» por stdout. La música ya viene codificada en musica/<estilo>-<segundos>.aacf (la hace musica.cjs).
const { chromium } = require('/root/pw/node_modules/playwright-core')
const fs = require('fs'), path = require('path')
const dir = process.argv[2], solo = process.argv.slice(3).map(Number)
const RUTA = '/root/.cache/ms-playwright'
const EXE = RUTA + '/' + fs.readdirSync(RUTA).filter(d => d.startsWith('chromium-')).sort().pop() + '/chrome-linux64/chrome'
// La tipografía de la demo se baja antes de abrir el navegador, que no sale a internet. Si algo falla, el video usa Inter.
const AG = { 'user-agent': 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36' }
const bajar = async u => { const r = await fetch(u, { headers: AG, signal: AbortSignal.timeout(15000) }); if (!r.ok) throw new Error(`${r.status} ${u}`); return Buffer.from(await r.arrayBuffer()) }
async function fuentes(f) {
  const sale = []
  for (const rol of ['titulo', 'cuerpo']) {
    if (!f?.[rol]?.familia) continue
    try {
      let l = f[rol].archivos
      if (!l?.length) {
        const css = String(await bajar(`https://fonts.googleapis.com/css2?family=${encodeURIComponent(f[rol].familia)}:wght@400;500;600`))
        l = [...css.matchAll(/\/\* latin \*\/\s*@font-face\s*{([^}]*)}/g)].map(m => ({ peso: /font-weight:\s*([\d ]+)/.exec(m[1])[1].trim(), url: /url\((https:\/\/fonts\.gstatic\.com\/[^)]+)\)/.exec(m[1])[1] }))
      }
      for (const [i, a] of l.entries()) { const n = `fuente-${rol}-${i}`; fs.writeFileSync(path.join(dir, n), await bajar(a.url)); sale.push({ rol, n, peso: a.peso }) }
    } catch (e) { console.error('Tipografía: ' + e.message) }
  }
  return sale
}
;(async () => {
  const guion = JSON.parse(fs.readFileSync(path.join(dir, 'guion.json'), 'utf8'))
  const { marca, tomas } = JSON.parse(fs.readFileSync(path.join(dir, 'tomas.json'), 'utf8'))
  const b = await chromium.launch({ headless: true, executablePath: EXE, args: ['--no-sandbox', '--disable-dev-shm-usage'] })
  const p = await b.newPage()
  p.on('pageerror', e => console.error(e.message))
  await p.route('**/*', r => {
    const u = new URL(r.request().url()).pathname
    if (u === '/') return r.fulfill({ contentType: 'text/html', body: '<!doctype html><meta charset=utf-8><script src="/pelicula.js"></script>' })
    const f = u.startsWith('/t/') ? path.join(dir, path.basename(u)) : path.join(__dirname, u.startsWith('/musica/') ? 'musica' : '', path.basename(u))
    return fs.existsSync(f) ? r.fulfill({ path: f }) : r.fulfill({ status: 404, body: '' })
  })
  await p.goto('http://localhost:4599/')
  const tmp = path.join(dir, 'video.tmp.mp4'), fd = fs.openSync(tmp, 'w')
  await p.exposeFunction('trozo', s => { fs.writeSync(fd, Buffer.from(s, 'base64')) })
  await p.exposeFunction('avance', n => { process.stdout.write(`PROGRESO ${n}\n`) })
  await p.evaluate(a => cargar(a), { guion, marca, tomas, letras: await fuentes(guion.fuentes) })
  const foto = async (t, f) => fs.writeFileSync(path.join(dir, f), Buffer.from((await p.evaluate(x => cuadro(x), t)).split(',')[1], 'base64'))
  if (solo.length) for (const t of solo) await foto(t, `c${t}.jpg`)
  else {
    await foto(await p.evaluate(() => momentoPortada()), 'portada.jpg')
    const i = await p.evaluate(() => filmar())
    fs.closeSync(fd); fs.renameSync(tmp, path.join(dir, 'video.mp4'))
    process.stdout.write('LISTO ' + JSON.stringify(i) + '\n')
  }
  if (solo.length) fs.rmSync(tmp, { force: true })
  await b.close()
})().catch(e => { console.error(String((e && e.message) || e).split('\n')[0]); process.exit(1) })
