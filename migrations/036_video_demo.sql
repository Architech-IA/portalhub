-- Videos promocionales de la demo, generados por el Motor. Cada fila es una versión; los archivos viven en /opt/portalhub/videos/<id>/.
CREATE TABLE IF NOT EXISTS "VideoDemo" (
  id text PRIMARY KEY,
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  numero integer NOT NULL,
  estado text NOT NULL DEFAULT 'EN_COLA' CHECK (estado IN ('EN_COLA', 'GENERANDO', 'LISTO', 'ERROR')),
  progreso text,
  error text,
  parametros jsonb NOT NULL DEFAULT '{}'::jsonb,
  guion jsonb,
  desde text,
  bytes bigint,
  "creadoPorId" text NOT NULL,
  "creadoPorNombre" text NOT NULL,
  "createdAt" timestamptz NOT NULL DEFAULT now(),
  "updatedAt" timestamptz NOT NULL DEFAULT now(),
  UNIQUE ("solucionId", numero)
);
