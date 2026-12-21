-- summary_stats.sql: scalar statistics cited inline in the manuscript.
-- Output: headerless `key<TAB>value` rows, sorted by key.
-- The square root uses Newton's method in a recursive CTE, so the query
-- does not depend on SQLite being built with the optional math functions.
.headers off
.mode tabs
WITH
v AS (SELECT sensor, CAST(day AS REAL) AS d, CAST(value AS REAL) AS x FROM readings),
s AS (SELECT count(*) AS n, avg(x) AS mx, avg(d) AS md,
             count(DISTINCT sensor) AS ns, count(DISTINCT d) AS nd FROM v),
c AS (SELECT s.n, s.mx, s.md, s.ns, s.nd,
             sum((v.x - s.mx) * (v.x - s.mx)) AS sxx,
             sum((v.d - s.md) * (v.d - s.md)) AS sdd,
             sum((v.d - s.md) * (v.x - s.mx)) AS sdx
      FROM v, s),
r AS (SELECT n, ns, nd, mx,
             sxx / (n - 1)               AS var,
             sdx / sdd                   AS slope,
             mx - (sdx / sdd) * md       AS intercept,
             (sdx * sdx) / (sdd * sxx)   AS r2
      FROM c),
sq (i, g) AS (
  SELECT 0, (SELECT var FROM r)
  UNION ALL
  SELECT i + 1, (g + (SELECT var FROM r) / g) / 2 FROM sq WHERE i < 40
),
out (key, value) AS (
  SELECT 'n_readings', printf('%d', n)            FROM r UNION ALL
  SELECT 'n_sensors',  printf('%d', ns)           FROM r UNION ALL
  SELECT 'n_days',     printf('%d', nd)           FROM r UNION ALL
  SELECT 'mean',       printf('%.2f', mx)         FROM r UNION ALL
  SELECT 'sd',         printf('%.2f', (SELECT g FROM sq WHERE i = 40)) UNION ALL
  SELECT 'slope',      printf('%.3f', slope)      FROM r UNION ALL
  SELECT 'intercept',  printf('%.2f', intercept)  FROM r UNION ALL
  SELECT 'r_squared',  printf('%.3f', r2)         FROM r
)
SELECT key, value FROM out ORDER BY key;
