-- Vínculo muchos a muchos entre reuniones del calendario y soluciones (proyectos). Migración ADITIVA.
CREATE TABLE IF NOT EXISTS "ReunionSolucion" (
  "meetingId"  text NOT NULL REFERENCES "Meeting"(id) ON DELETE CASCADE,
  "solucionId" text NOT NULL REFERENCES "Solucion"(id) ON DELETE CASCADE,
  "faseClave"  text,
  nota         text,
  origen       text NOT NULL DEFAULT 'MANUAL' CHECK (origen IN ('MANUAL','SUGERIDA')),
  "creadoPor"  text,
  "createdAt"  timestamp(3) NOT NULL DEFAULT now(),
  PRIMARY KEY ("meetingId", "solucionId")
);
CREATE INDEX IF NOT EXISTS "ReunionSolucion_sol_idx" ON "ReunionSolucion" ("solucionId");
ALTER TABLE "ReunionSolucion" OWNER TO portal_app;
