-- Riesgos asociados (fase Propuesta): entra al catálogo para que sus cambios lleguen a la propuesta comercial y al revés.
INSERT INTO "ArtefactoTipo" (clave, nombre, familia, descripcion, "faseDuena", entradas, productor, aprobador, visibilidad, destino, consumidores, vigencia, "entregableClaves", fuente, orden) VALUES
('riesgos','Riesgos asociados','Descubrimiento','Riesgos del proyecto que se propone: probabilidad, impacto, prevención y responsable.','propuesta','["acta_diagnostico","estimacion","registro_demo","spec_demo"]','Agente de preventa','Responsable del proyecto','INTERNO','Hub (documento de fase)','["propuesta_comercial"]','Obsoleto si cambia el alcance','["riesgos_asociados"]','{"tipo":"documento_fase"}',55)
ON CONFLICT (clave) DO NOTHING;
UPDATE "ArtefactoTipo" SET entradas = entradas || '["riesgos"]'::jsonb, "updatedAt" = NOW() WHERE clave = 'propuesta_comercial' AND NOT entradas ? 'riesgos';
