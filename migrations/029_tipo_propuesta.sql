-- Los documentos de entregables «propuesta…» nacen con tipo «propuesta» (solo ellos llevan el botón «Marcar como enviada»).
CREATE OR REPLACE FUNCTION proyecto_documento_tipo() RETURNS trigger AS $$
BEGIN
  IF NEW."tipoPlantilla" = 'documento' AND NEW."entregableClave" ILIKE '%propuesta%' THEN
    NEW."tipoPlantilla" := 'propuesta';
  END IF;
  RETURN NEW;
END $$ LANGUAGE plpgsql;
DROP TRIGGER IF EXISTS proyecto_documento_tipo_ins ON "ProyectoDocumento";
CREATE TRIGGER proyecto_documento_tipo_ins BEFORE INSERT ON "ProyectoDocumento" FOR EACH ROW EXECUTE FUNCTION proyecto_documento_tipo();
UPDATE "ProyectoDocumento" SET "tipoPlantilla" = 'propuesta' WHERE "tipoPlantilla" = 'documento' AND "entregableClave" ILIKE '%propuesta%';
