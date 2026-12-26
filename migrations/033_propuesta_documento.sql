-- La propuesta comercial es un documento de la fase 5: el catálogo debe reconocerlo para que los cambios se propaguen hacia y desde él.
UPDATE "ArtefactoTipo" SET "entregableClaves" = '["propuesta_comercial"]'::jsonb || "entregableClaves", "updatedAt" = NOW() WHERE clave = 'propuesta_comercial' AND NOT "entregableClaves" ? 'propuesta_comercial';
