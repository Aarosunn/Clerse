UPDATE nodes SET content_json = json_remove(content_json, '$.repos')
WHERE json_type(content_json, '$.repos') IS NOT NULL;
