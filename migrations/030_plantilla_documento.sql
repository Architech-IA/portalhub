-- Catálogo de plantillas de documento (por tipo): la estructura (Markdown) que la IA respeta y con la que arranca un documento vacío.
-- Un entregable de tipo documento apunta a una plantilla por su id (plantillaDoc) en vez de llevar el texto copiado.
-- Variables que se llenan solas al abrir un documento: {{proyecto}} y {{fecha}}.
CREATE TABLE IF NOT EXISTS "PlantillaDocumento" (
  id               text PRIMARY KEY,
  nombre           text NOT NULL,
  tipo             text NOT NULL DEFAULT 'otro',
  descripcion      text,
  estructura       text NOT NULL DEFAULT '',
  marca            boolean NOT NULL DEFAULT true,
  version          integer NOT NULL DEFAULT 1,
  estado           text NOT NULL DEFAULT 'ACTIVA',
  "actualizadoPor" text,
  "createdAt"      timestamp(3) NOT NULL DEFAULT NOW(),
  "updatedAt"      timestamp(3) NOT NULL DEFAULT NOW()
);
ALTER TABLE "PlantillaDocumento" OWNER TO portal_app;
CREATE INDEX IF NOT EXISTS "PlantillaDocumento_tipo_idx" ON "PlantillaDocumento" (tipo, estado);

INSERT INTO "PlantillaDocumento" (id, nombre, tipo, descripcion, estructura) VALUES
('acta-diagnostico', 'Acta de reunión de diagnóstico', 'acta', 'Entender el dolor, los objetivos y las restricciones del cliente.', $p$# Acta de reunión de diagnóstico

## 1. Ficha de la reunión

| Campo | Dato |
|---|---|
| Proyecto | {{proyecto}} |
| Fecha, hora y lugar | |
| Tipo de reunión | Diagnóstico |
| Facilitó | |
| Levantó el acta | |

## 2. Asistentes

| Nombre | Cargo | Empresa |
|---|---|---|
| | | |

## 3. Objetivo

Entender el problema, los objetivos y las restricciones del cliente para cerrar la fase de Diagnóstico.

## 4. Resumen de lo tratado

### Dolor del cliente

### Objetivos y criterio de éxito

### Operación actual

### Restricciones

## 5. Decisiones

| N.º | Decisión | Decidió |
|---|---|---|
| D1 | | |

## 6. Acuerdos y tareas

| Tarea | Responsable | Fecha | Estado |
|---|---|---|---|
| | | | Pendiente |

## 7. Pendientes y preguntas abiertas

## 8. Riesgos o bloqueos

## 9. Próxima reunión

## 10. Aprobación

Aprobada por: pendiente
$p$),
('acta-seguimiento', 'Acta de reunión de seguimiento', 'acta', 'Revisar el avance frente a lo acordado y destrabar bloqueos.', $p$# Acta de reunión de seguimiento

## 1. Ficha de la reunión

| Campo | Dato |
|---|---|
| Proyecto | {{proyecto}} |
| Fecha, hora y lugar | |
| Tipo de reunión | Seguimiento |
| Facilitó | |
| Levantó el acta | |

## 2. Asistentes

| Nombre | Cargo | Empresa |
|---|---|---|
| | | |

## 3. Objetivo

Revisar el avance frente a lo acordado y resolver los bloqueos.

## 4. Avance frente a lo acordado

| Compromiso | Estado | Comentario |
|---|---|---|
| | | |

## 5. Bloqueos y riesgos

| Bloqueo o riesgo | Impacto | Quién lo resuelve |
|---|---|---|
| | | |

## 6. Decisiones

| N.º | Decisión | Decidió |
|---|---|---|
| D1 | | |

## 7. Acuerdos y tareas

| Tarea | Responsable | Fecha | Estado |
|---|---|---|---|
| | | | Pendiente |

## 8. Próxima reunión

## 9. Aprobación

Aprobada por: pendiente
$p$),
('acta-comite', 'Acta de comité o decisión', 'acta', 'Elegir entre opciones y dejar constancia de quién decidió y por qué.', $p$# Acta de comité de decisión

## 1. Ficha de la reunión

| Campo | Dato |
|---|---|
| Proyecto | {{proyecto}} |
| Fecha, hora y lugar | |
| Tipo de reunión | Comité de decisión |
| Facilitó | |
| Levantó el acta | |

## 2. Asistentes

| Nombre | Cargo | Empresa |
|---|---|---|
| | | |

## 3. Asunto a decidir

## 4. Opciones evaluadas

| Opción | A favor | En contra | Costo y plazo |
|---|---|---|---|
| | | | |

## 5. Decisión final

| N.º | Decisión | Decidió | Justificación |
|---|---|---|---|
| D1 | | | |

## 6. Impacto en alcance, tiempo y costo

## 7. Acuerdos y tareas

| Tarea | Responsable | Fecha | Estado |
|---|---|---|---|
| | | | Pendiente |

## 8. Aprobación

Aprobada por: pendiente
$p$),
('acta-cierre', 'Acta de cierre o entrega', 'acta', 'Dejar constancia de lo entregado y de la aceptación del cliente.', $p$# Acta de cierre o entrega

## 1. Ficha de la reunión

| Campo | Dato |
|---|---|
| Proyecto | {{proyecto}} |
| Fecha, hora y lugar | |
| Tipo de reunión | Cierre o entrega |
| Facilitó | |
| Levantó el acta | |

## 2. Asistentes

| Nombre | Cargo | Empresa |
|---|---|---|
| | | |

## 3. Entregables revisados

| Entregable | Estado | Observaciones |
|---|---|---|
| | | |

## 4. Aceptación del cliente

## 5. Pendientes posteriores a la entrega

| Pendiente | Responsable | Fecha |
|---|---|---|
| | | |

## 6. Lecciones aprendidas

## 7. Firmas

Aceptado por: pendiente
$p$),
('informe-avance', 'Informe de avance', 'informe', 'Estado del proyecto en un periodo: logros, hitos, riesgos y próximos pasos.', $p$# Informe de avance

## 1. Resumen

| Campo | Dato |
|---|---|
| Proyecto | {{proyecto}} |
| Fecha del informe | {{fecha}} |
| Periodo | |
| Elaboró | |

## 2. Logros del periodo

## 3. Hitos

| Hito | Fecha | Estado |
|---|---|---|
| | | |

## 4. Riesgos y bloqueos

| Riesgo | Impacto | Acción |
|---|---|---|
| | | |

## 5. Próximos pasos

| Tarea | Responsable | Fecha |
|---|---|---|
| | | |
$p$)
ON CONFLICT (id) DO NOTHING;

-- El entregable «Acta» del Diagnóstico pasa a usar la plantilla del catálogo en vez de llevar el texto copiado.
UPDATE "PlantillaFasesAjuste" SET
  fases = jsonb_set(fases, '{diagnostico,requeridos}',
    (SELECT jsonb_agg(CASE WHEN e->>'clave' = 'acta' THEN (e - 'estructura') || jsonb_build_object('plantillaDoc', 'acta-diagnostico') ELSE e END ORDER BY ord)
       FROM jsonb_array_elements(fases->'diagnostico'->'requeridos') WITH ORDINALITY AS t(e, ord)), true),
  version = version + 1, "updatedAt" = NOW()
WHERE fases->'diagnostico'->'requeridos' IS NOT NULL AND EXISTS (SELECT 1 FROM jsonb_array_elements(fases->'diagnostico'->'requeridos') x WHERE x->>'clave' = 'acta' AND x ? 'estructura');
