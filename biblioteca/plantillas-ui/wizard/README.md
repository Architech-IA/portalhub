# Asistente por pasos (wizard)

**Estructura:** indicador de pasos (con el actual resaltado) → título y ayuda del paso → pocos campos → Atrás / Siguiente → resumen final para confirmar.

**Reglas**
- 3–5 pasos; cada uno agrupa campos que van juntos y no pasa de 4–5 campos. Al final, un resumen editable antes de enviar.
- El indicador dice «Paso 2 de 4» con texto además de la barra o los círculos; los pasos hechos llevan ✓.
- Validar al pasar al siguiente paso, no al teclear; el error va junto al campo y el foco salta al primero inválido.
- Atrás nunca pierde lo escrito; el avance se conserva si se recarga la página (borrador en servidor o `localStorage`).
- «Siguiente» sin prisa: se desactiva con spinner mientras guarda; el último paso dice la acción real («Enviar cotización»), no «Siguiente».
- Se puede salir con una confirmación si hay cambios sin guardar.
- 375 px: un solo paso por pantalla, botones de ancho completo, indicador compacto («2/4»).

```tsx
export function Pasos({ actual, titulos }: { actual: number; titulos: string[] }) {
  return (
    <ol className="flex items-center gap-2" aria-label={`Paso ${actual + 1} de ${titulos.length}`}>
      {titulos.map((t, i) => (
        <li key={t} aria-current={i === actual ? 'step' : undefined} className="flex items-center gap-2 text-xs">
          <span className="grid h-6 w-6 place-items-center rounded-full border">{i < actual ? '✓' : i + 1}</span>
          <span className={i === actual ? 'font-semibold' : ''}>{t}</span>
        </li>
      ))}
    </ol>
  )
}
```
