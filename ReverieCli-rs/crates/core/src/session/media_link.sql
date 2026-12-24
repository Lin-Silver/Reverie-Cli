-- Only locate the candidate. saved_media_call verifies the durable run, transcript and events.
WITH tools AS (
    SELECT c.revision, json_extract(m.payload, '$.tool_call_id') AS call_id,
           json_extract(m.payload, '$.content') AS body
    FROM messages m JOIN conversations c ON c.id = m.session_id
    JOIN navigation n ON n.key = 'selected' AND n.value = c.id
    WHERE m.session_id = ?1 AND c.deleted = 0
      AND json_extract(m.payload, '$.role') = 'tool'
      AND json_extract(m.payload, '$.name') IN ('text_to_image', 'text_to_video')
)
SELECT json_extract(t.body, '$.data.media.identity.run_id') AS run_id, t.call_id, t.revision
FROM tools t, json_each(CASE WHEN json_valid(t.body) THEN t.body END, '$.data.media.artifacts') a
WHERE CASE WHEN a.type = 'object' THEN json_extract(a.value, '$.relative_path') END = ?2
LIMIT 2
