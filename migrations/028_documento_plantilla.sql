-- Configuración de plantilla de cada documento del proyecto: si lleva la marca y de qué tipo es.
ALTER TABLE "ProyectoDocumento" ADD COLUMN IF NOT EXISTS "plantilla" BOOLEAN NOT NULL DEFAULT true;
ALTER TABLE "ProyectoDocumento" ADD COLUMN IF NOT EXISTS "tipoPlantilla" TEXT NOT NULL DEFAULT 'documento';
