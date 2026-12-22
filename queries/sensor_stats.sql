-- sensor_stats.sql: per-sensor drift and spread, used by #claim() tests.
-- Output: headerless `key<TAB>value<TAB>unit<TAB>description<TAB>limits` rows
-- (slope_<sensor>, range_<sensor>), sorted by key, with fixed-precision floats.
.headers off
-- Not .mode tabs: since version 3.52 it puts some values in quotes.
.mode list
.separator "\t"
WITH
v AS (SELECT sensor, CAST(day AS REAL) AS d, CAST(value AS REAL) AS x FROM readings),
m AS (SELECT sensor, avg(d) AS md, avg(x) AS mx, min(x) AS lo, max(x) AS hi
      FROM v GROUP BY sensor),
c AS (SELECT m.sensor, m.lo, m.hi,
             sum((v.d - m.md) * (v.x - m.mx)) AS sdx,
             sum((v.d - m.md) * (v.d - m.md)) AS sdd
      FROM v JOIN m ON m.sensor = v.sensor GROUP BY m.sensor),
out (key, value, unit, description, limits) AS (
  SELECT 'slope_' || sensor, printf('%.3f', sdx / sdd), 'a.u./day',
         'OLS slope of reading on day for sensor ' || sensor, '-' FROM c UNION ALL
  SELECT 'range_' || sensor, printf('%.2f', hi - lo),   'a.u.',
         'Range (max - min) of all readings from sensor ' || sensor, '>=0' FROM c
)
SELECT key, value, unit, description, limits FROM out ORDER BY key;
