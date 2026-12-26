INSERT INTO workspace VALUES (1, 'Northlight');
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 45)
INSERT INTO projects SELECT i, CASE i WHEN 1 THEN 'Warehouse move' ELSE 'Site survey ' || i END,
 CASE i % 3 WHEN 1 THEN 'active' WHEN 2 THEN 'paused' ELSE 'done' END, i * 350 FROM n;
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 30)
INSERT INTO tasks SELECT i, 1 + i % 2, 'Checklist item ' || i, i % 2 FROM n;
WITH RECURSIVE n(i) AS (SELECT 3 UNION ALL SELECT i + 1 FROM n WHERE i < 25)
INSERT INTO members SELECT i, 'Crew member ' || i, 'crew' || i || '@northlight.example', 'member' FROM n;
