SELECT sequence, payload, digest,
       CASE WHEN json_extract(payload, '$.role') = 'Reverie'
            THEN json_set(payload, '$.role', 'assistant') ELSE payload END AS wire
FROM messages WHERE session_id = ? ORDER BY sequence
