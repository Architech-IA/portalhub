-- Memoria que se escribe sola: versiones «automáticas» con las líneas exactas que pusieron (para verlas y deshacerlas) y
-- hasta dónde se ha leído cada sesión y cada documento. Aditiva y repetible.
ALTER TABLE "ProyectoMemoriaVersion" ADD COLUMN IF NOT EXISTS ops jsonb;
ALTER TABLE "ProyectoMemoriaVersion" ADD COLUMN IF NOT EXISTS "deshechaPor" text;
ALTER TABLE "ProyectoMemoriaVersion" ADD COLUMN IF NOT EXISTS "deshechaEn" timestamp(3);
ALTER TABLE "ProyectoMemoriaPropuesta" ADD COLUMN IF NOT EXISTS ops jsonb;
ALTER TABLE "ProyectoMemoriaPropuesta" ADD COLUMN IF NOT EXISTS fuente text;
ALTER TABLE "ProyectoSesion" ADD COLUMN IF NOT EXISTS "memoriaHasta" integer;
ALTER TABLE "ProyectoSesion" ADD COLUMN IF NOT EXISTS "memoriaFallos" integer NOT NULL DEFAULT 0;
ALTER TABLE "ProyectoSesion" ADD COLUMN IF NOT EXISTS "memoriaReintento" timestamp(3);

CREATE TABLE IF NOT EXISTS "MemoriaFuente" (
  "solucionId" text NOT NULL,
  clave text NOT NULL,
  contenido text NOT NULL,
  fallos integer NOT NULL DEFAULT 0,
  reintento timestamp(3),
  "updatedAt" timestamp(3) NOT NULL DEFAULT NOW(),
  PRIMARY KEY ("solucionId", clave)
);

-- Lo ya conversado cuenta como leído: solo se procesa lo nuevo.
UPDATE "ProyectoSesion" s SET "memoriaHasta" = COALESCE((SELECT MAX(m.orden) FROM "ProyectoMensaje" m WHERE m."sesionId" = s.id), 0)
 WHERE s."memoriaHasta" IS NULL;
