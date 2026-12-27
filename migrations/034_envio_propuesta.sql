-- Aprobación de una versión concreta de la propuesta comercial (con su valor) y rastro del envío.
CREATE TABLE IF NOT EXISTS "PropuestaAprobacion" (
  id text PRIMARY KEY DEFAULT gen_random_uuid()::text,
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  "faseClave" text NOT NULL,
  "entregableClave" text NOT NULL,
  version integer NOT NULL,
  valor numeric(16,2) NOT NULL CHECK (valor > 0),
  nota text,
  "aprobadoPorId" text NOT NULL,
  "aprobadoPorNombre" text NOT NULL,
  "createdAt" timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS "PropuestaAprobacion_doc" ON "PropuestaAprobacion" ("solucionId", "faseClave", "entregableClave", "createdAt" DESC);
ALTER TABLE "Documento" ADD COLUMN IF NOT EXISTS "aprobacionId" text;
ALTER TABLE "Documento" ADD COLUMN IF NOT EXISTS "versionOrigen" integer;
ALTER TABLE "Documento" ADD COLUMN IF NOT EXISTS "valorPropuesta" numeric(16,2);
