-- sensor_stats.sql: per-sensor drift and spread, used by #claim() tests.
-- Output: headerless `key<TAB>value` rows (slope_<sensor>, range_<sensor>),
-- sorted by key, with fixed-precision floats.
.headers off
.mode tabs
WITH
v AS (SELECT sensor, CAST(day AS REAL) AS d, CAST(value AS REAL) AS x FROM readings),
m AS (SELECT sensor, avg(d) AS md, avg(x) AS mx, min(x) AS lo, max(x) AS hi
      FROM v GROUP BY sensor),
c AS (SELECT m.sensor, m.lo, m.hi,
             sum((v.d - m.md) * (v.x - m.mx)) AS sdx,
             sum((v.d - m.md) * (v.d - m.md)) AS sdd
      FROM v JOIN m ON m.sensor = v.sensor GROUP BY m.sensor),
out (key, value) AS (
  SELECT 'slope_' || sensor, printf('%.3f', sdx / sdd) FROM c UNION ALL
  SELECT 'range_' || sensor, printf('%.2f', hi - lo)   FROM c
)
SELECT key, value FROM out ORDER BY key;
