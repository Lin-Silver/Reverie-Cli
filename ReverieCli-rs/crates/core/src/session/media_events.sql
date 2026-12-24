SELECT id, digest FROM conversation_events
WHERE session_id = ? AND instr(id, ? || ':') = 1
ORDER BY id
