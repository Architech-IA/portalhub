# Tablero kanban

**Estructura:** una columna por estado (con su conteo) → tarjetas con lo esencial → mover una tarjeta cambia su estado.

**Reglas**
- 3–6 columnas; el orden es el del proceso, de izquierda a derecha. Cada encabezado muestra el nombre y cuántas tarjetas tiene.
- La tarjeta muestra solo lo necesario para decidir (nombre, valor, una señal de urgencia); el resto va en la vista de detalle al abrirla.
- Mover con arrastrar y soltar **y** con una alternativa de teclado o menú («Mover a…»): arrastrar nunca es la única forma.
- Mientras se arrastra: la tarjeta se levanta (sombra), la columna destino se resalta; al soltar se guarda y se puede deshacer.
- Columna vacía: mensaje corto con la acción («Nada por cotizar. Arrastra aquí una solicitud»).
- 375 px: las columnas se desplazan en horizontal (`overflow-x-auto`, ancho mínimo 220 px) o se muestran de una en una con pestañas.
- El estado se ve también con texto («● Vence hoy»), nunca solo con color.

```tsx
export function Columna({ titulo, tarjetas, onMover }: { titulo: string; tarjetas: { id: string; nombre: string; detalle: string }[]; onMover: (id: string) => void }) {
  return (
    <section aria-label={titulo} className="min-w-[220px] rounded-xl border p-2" style={{ borderColor: 'var(--linea)' }}>
      <h3 className="flex justify-between px-1 pb-2 text-xs font-medium">{titulo}<span>{tarjetas.length}</span></h3>
      {tarjetas.length === 0 && <p className="px-1 py-4 text-xs" role="status">Nada en esta etapa.</p>}
      {tarjetas.map(t => (
        <article key={t.id} draggable className="mb-2 rounded-lg border p-2 text-sm">
          <b className="block">{t.nombre}</b><span className="text-xs">{t.detalle}</span>
          <button className="mt-1 text-xs underline" onClick={() => onMover(t.id)}>Mover a…</button>
        </article>
      ))}
    </section>
  )
}
```
