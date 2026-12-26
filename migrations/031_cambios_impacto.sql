-- Cambios que se propagan (pasos 3 y 4 de «cambios aguas arriba»): cada cambio de un artefacto queda registrado con su impacto,
-- y lo que dependía de él queda «por revisar» hasta que una persona lo cierra. Aditivo y repetible; solo lo usa portalhub.

-- Última versión vista de cada artefacto: es con lo que se compara para saber que algo cambió.
CREATE TABLE IF NOT EXISTS "ArtefactoVista" (
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  clave        text NOT NULL,
  version      integer NOT NULL,
  "updatedAt"  timestamp(3) NOT NULL DEFAULT NOW(),
  PRIMARY KEY ("solucionId", clave)
);

-- Auditoría: quién cambió qué, de qué versión a cuál y a qué afectó. No se borra ni se edita.
CREATE TABLE IF NOT EXISTS "ArtefactoCambio" (
  id              text PRIMARY KEY,
  "solucionId"    text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  clave           text NOT NULL,
  nombre          text NOT NULL,
  "versionAntes"  integer NOT NULL,
  "versionDespues" integer NOT NULL,
  "porNombre"     text,
  impacto         jsonb NOT NULL DEFAULT '{}'::jsonb,
  "createdAt"     timestamp(3) NOT NULL DEFAULT NOW()
);
CREATE INDEX IF NOT EXISTS "ArtefactoCambio_sol_idx" ON "ArtefactoCambio" ("solucionId", "createdAt" DESC);

CREATE TABLE IF NOT EXISTS "RevisionPendiente" (
  id              text PRIMARY KEY,
  "solucionId"    text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  "cambioId"      text NOT NULL REFERENCES "ArtefactoCambio"(id) ON DELETE CASCADE,
  origen          text NOT NULL,                       -- artefacto que cambió
  tipo            text NOT NULL,                       -- ARTEFACTO | TAREA | PRUEBA | CODIGO
  ref             text NOT NULL,
  titulo          text NOT NULL,
  fase            text,
  motivo          text NOT NULL,
  estado          text NOT NULL DEFAULT 'PENDIENTE',   -- PENDIENTE | REVISADO
  "revisadoPor"   text,
  "revisadoEn"    timestamp(3),
  nota            text,
  "createdAt"     timestamp(3) NOT NULL DEFAULT NOW(),
  "actualizadoEn" timestamp(3) NOT NULL DEFAULT NOW()
);
CREATE UNIQUE INDEX IF NOT EXISTS "RevisionPendiente_abierta_idx" ON "RevisionPendiente" ("solucionId", tipo, ref, origen) WHERE estado = 'PENDIENTE';

-- Los documentos de la demo no estaban en el mapa de dependencias: cambiar la spec no avisaba a nadie.
INSERT INTO "ArtefactoTipo" (clave, nombre, familia, descripcion, "faseDuena", entradas, productor, aprobador, "entregableClaves", fuente, orden) VALUES
 ('spec_demo', 'Spec de la demo', 'Descubrimiento', 'Qué debe hacer la demo o el MVP y con qué criterios se valida.', 'diagnostico', '["acta_diagnostico","briefing"]', 'IA con revisión', 'Líder de preventa', '["spec_demo"]', '{"tipo":"documento_fase"}', 46),
 ('escalon_demo', 'Escalón de la demo', 'Descubrimiento', 'Si se hace resumen, presentación, prototipo o MVP, y por qué.', 'demo', '["spec_demo"]', 'IA con revisión', 'Líder de preventa', '["definir_escalon"]', '{"tipo":"documento_fase"}', 47),
 ('registro_demo', 'Registro de lo mostrado y prometido', 'Descubrimiento', 'Lo que se le mostró al cliente y los compromisos asumidos.', 'demo', '["spec_demo"]', 'Equipo', 'Líder de preventa', '["registro_demo"]', '{"tipo":"documento_fase"}', 48)
ON CONFLICT (clave) DO NOTHING;
UPDATE "ArtefactoTipo" SET entradas = entradas || '["spec_demo"]', "updatedAt" = NOW() WHERE clave IN ('arquitectura', 'disenoTecnico', 'prd', 'estimacion') AND NOT entradas ? 'spec_demo';
UPDATE "ArtefactoTipo" SET entradas = entradas || '["registro_demo"]', "updatedAt" = NOW() WHERE clave IN ('propuesta_comercial', 'estimacion') AND NOT entradas ? 'registro_demo';
