// Prepara la música del video (se ejecuta una vez en un PC con Edge, que sí codifica AAC): node musica.cjs → musica/<estilo>-<segundos>.aacf
// Formato: bloques [longitud u16][datos]; el primero es la configuración del decodificador AAC. La melodía se sintetiza aquí: no usa audio de terceros.
const { chromium } = require('playwright-core'); const fs = require('fs'), path = require('path')
;(async () => {
  const b = await chromium.launch({ channel: 'msedge' }), p = await b.newPage()
  await p.route('**/*', r => r.fulfill({ contentType: 'text/html', body: '<meta charset=utf-8>' })); await p.goto('http://localhost:4599/')
  fs.mkdirSync(path.join(__dirname, 'musica'), { recursive: true })
  for (const estilo of ['energica', 'tranquila']) for (const DUR of [15, 30, 45, 60]) {
    const r = await p.evaluate(async ([estilo, DUR]) => {
      const sr = 48000, ac = new OfflineAudioContext(2, sr * DUR, sr), en = estilo === 'energica', B = en ? .6 : .8, m = ac.createGain(), co = ac.createDynamicsCompressor(); m.connect(co).connect(ac.destination)
      m.gain.value = .8; m.gain.setValueAtTime(.8, DUR - 2.2); m.gain.linearRampToValueAtTime(0, DUR - .1)
      const f = n => 440 * 2 ** ((n - 69) / 12), dl = ac.createDelay(1), fb = ac.createGain(), wet = ac.createGain(); dl.delayTime.value = B * .75; fb.gain.value = .35; wet.gain.value = .3; dl.connect(fb).connect(dl); dl.connect(wet).connect(m)
      const v = (ty, n, t, d, a, lp, at = .005, send) => { const o = ac.createOscillator(), q = ac.createGain(), l = ac.createBiquadFilter(); o.type = ty; o.frequency.value = f(n); l.frequency.value = lp; q.gain.setValueAtTime(0, t); q.gain.linearRampToValueAtTime(a, t + at); q.gain.setTargetAtTime(0, t + Math.max(at, d * .5), d * .3); o.connect(l).connect(q).connect(m); if (send) q.connect(dl); o.start(t); o.stop(t + d * 2.5) }
      const nb = ac.createBuffer(1, sr * .1, sr), nd = nb.getChannelData(0); let sd = 1; for (let i = 0; i < nd.length; i++) { sd = (sd * 16807) % 2147483647; nd[i] = (sd / 1073741823 - 1) * (1 - i / nd.length) ** 4 }
      const CH = en ? [[57, 60, 64, 69], [53, 57, 60, 65], [60, 64, 67, 72], [55, 59, 62, 67]] : [[60, 64, 67, 71], [57, 60, 64, 67], [53, 57, 60, 64], [55, 59, 62, 69]]
      const N = Math.floor((DUR - 1) / B), cae = Math.floor((DUR - 3) / B)
      for (let b = 0; b < N; b++) {
        const t = b * B, ch = CH[Math.floor(b / 4) % 4]
        if (b % 4 === 0) ch.slice(0, 3).forEach(n => { v(en ? 'sawtooth' : 'triangle', n, t, B * 4, en ? .045 : .09, en ? 900 : 1400, .35); v('sawtooth', n + .08, t, B * 4, en ? .04 : .015, 900, .35) })
        if (b >= 5) {
          if (en || b % 2 === 0) v('triangle', ch[0] - 24 + (ch[0] < 55 ? 12 : 0), t, en ? .45 : 1.1, .3, 400)
          ;[0, 1].forEach(h => { if (en || (b * 2 + h) % 3 !== 2) v('triangle', ch[[0, 2, 1, 3, 2, 3, 1, 2][(b * 2 + h) % 8]] + 12, t + h * B / 2, en ? .22 : .5, en ? .11 : .08, en ? 3500 : 2200, .004, 1) })
          if (en && b < cae) {
            const o = ac.createOscillator(), q = ac.createGain(); o.frequency.setValueAtTime(130, t); o.frequency.exponentialRampToValueAtTime(45, t + .12); q.gain.setValueAtTime(.5, t); q.gain.exponentialRampToValueAtTime(.001, t + .28); o.connect(q).connect(m); o.start(t); o.stop(t + .3)
            const s = ac.createBufferSource(), hq = ac.createGain(), hp = ac.createBiquadFilter(); s.buffer = nb; hp.type = 'highpass'; hp.frequency.value = 7000; hq.gain.value = .14; s.connect(hp).connect(hq).connect(m); s.start(t + B / 2)
          }
        }
      }
      const mb = await ac.startRendering(), N2 = mb.length, A = []; let ad, er, pico = 0; for (const x of mb.getChannelData(0)) pico = Math.max(pico, Math.abs(x))
      const ae = new AudioEncoder({ output: (k, mm) => { const d = new Uint8Array(k.byteLength); k.copyTo(d); A.push(d); const x = mm?.decoderConfig?.description; if (x && !ad) ad = new Uint8Array(x.slice ? x.slice(0) : x) }, error: e => er = e }); ae.configure({ codec: 'mp4a.40.2', sampleRate: sr, numberOfChannels: 2, bitrate: 128000 })
      for (let i = 0; i < N2; i += 4800) { const n = Math.min(4800, N2 - i), d = new Float32Array(n * 2); [0, 1].forEach(c => d.set(mb.getChannelData(c).subarray(i, i + n), c * n)); ae.encode(new AudioData({ format: 'f32-planar', sampleRate: sr, numberOfFrames: n, numberOfChannels: 2, timestamp: i / sr * 1e6, data: d })) }
      await ae.flush(); if (er) throw er
      return { pico, l: [ad, ...A].map(x => btoa(String.fromCharCode(...x))) }
    }, [estilo, DUR])
    const out = Buffer.concat(r.l.flatMap(s => { const d = Buffer.from(s, 'base64'), n = Buffer.alloc(2); n.writeUInt16BE(d.length); return [n, d] }))
    fs.writeFileSync(path.join(__dirname, 'musica', `${estilo}-${DUR}.aacf`), out); console.log(estilo, DUR, r.l.length - 1, 'bloques', out.length, 'bytes', 'pico', r.pico.toFixed(2))
  }
  await b.close()
})().catch(e => { console.error(e); process.exit(1) })
