# Menú lateral + contenido

**Estructura:** menú lateral fijo (logo, secciones, ajustes) + barra superior (título de la sección, búsqueda, perfil) + área de contenido que cambia.

**Reglas**
- Una sola navegación principal: máximo 7 secciones; la actual va resaltada con color y peso, no solo color; `aria-current="page"`.
- Cada elemento del menú lleva icono y texto; el menú es un `<nav aria-label="Principal">`.
- El área de contenido es la única que hace scroll; el menú y la barra superior no se mueven.
- Menú lateral de 220–260 px; en 375 px se esconde tras un botón (☰) y se abre sobre el contenido con fondo atenuado.
- El título de la barra superior coincide con la sección activa; las acciones globales (buscar, perfil) viven a la derecha.
- La ruta de cada sección es una URL real (`/clientes`, `/polizas`) para poder compartirla y usar atrás/adelante.

```tsx
export function Shell({ children, activa }: { children: React.ReactNode; activa: string }) {
  const secciones = [['/', 'Resumen'], ['/clientes', 'Clientes'], ['/polizas', 'Pólizas']]
  return (
    <div className="grid min-h-screen md:grid-cols-[240px_1fr]">
      <nav aria-label="Principal" className="hidden md:block border-r p-3" style={{ borderColor: 'var(--linea)' }}>
        {secciones.map(([href, txt]) => (
          <a key={href} href={href} aria-current={activa === href ? 'page' : undefined}
             className={`block rounded-lg px-3 py-2 text-sm ${activa === href ? 'font-semibold' : ''}`}>{txt}</a>
        ))}
      </nav>
      <main className="p-4 overflow-y-auto">{children}</main>
    </div>
  )
}
```
