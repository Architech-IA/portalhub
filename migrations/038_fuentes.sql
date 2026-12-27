-- Tipografías importadas para la demo. Al quitar una se oculta, pero el archivo se sigue sirviendo: puede haber demos que ya la usan.
CREATE TABLE IF NOT EXISTS "ProyectoFuente" (
  id text PRIMARY KEY,
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  familia text NOT NULL,
  peso text NOT NULL,
  cursiva boolean NOT NULL DEFAULT false,
  formato text NOT NULL,
  archivo text NOT NULL,
  bytes integer NOT NULL,
  datos bytea NOT NULL,
  oculta boolean NOT NULL DEFAULT false,
  "creadoPorNombre" text NOT NULL,
  "createdAt" timestamptz NOT NULL DEFAULT now()
);
CREATE INDEX IF NOT EXISTS "ProyectoFuente_solucion" ON "ProyectoFuente" ("solucionId");
