-- Tarifas de la empresa (cada cambio es una fila; vale la última) y costos de cada proyecto (cada guardado es una versión).
CREATE TABLE IF NOT EXISTS "CostoTarifas" (
  id bigserial PRIMARY KEY,
  datos jsonb NOT NULL,
  "porId" text NOT NULL,
  "porNombre" text NOT NULL,
  "createdAt" timestamptz NOT NULL DEFAULT now()
);
CREATE TABLE IF NOT EXISTS "CostoProyecto" (
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  version integer NOT NULL,
  datos jsonb NOT NULL,
  "porId" text NOT NULL,
  "porNombre" text NOT NULL,
  "createdAt" timestamptz NOT NULL DEFAULT now(),
  PRIMARY KEY ("solucionId", version)
);
