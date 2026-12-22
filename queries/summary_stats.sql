-- summary_stats.sql: scalar statistics cited inline in the manuscript.
-- Output: headerless `key<TAB>value<TAB>unit<TAB>description<TAB>limits` rows,
-- sorted by key ('-' marks a dimensionless value or a count, or no limits).
-- limits are bounds mpdf verify checks on every build (int, >=0, [0,1]).
-- The square root uses Newton's method in a recursive CTE, so the query
-- does not depend on SQLite being built with the optional math functions.
.headers off
-- Not .mode tabs: since version 3.52 it puts some values in quotes.
.mode list
.separator "\t"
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
-- Readings per sensor per day: a single count when every sensor-day has the
-- same number of readings, otherwise 'varies'.
g AS (SELECT count(*) AS c FROM v GROUP BY sensor, d),
rp AS (SELECT CASE WHEN min(c) = max(c) THEN printf('%d', min(c)) ELSE 'varies' END AS rep FROM g),
sq (i, g) AS (
  SELECT 0, (SELECT var FROM r)
  UNION ALL
  SELECT i + 1, (g + (SELECT var FROM r) / g) / 2 FROM sq WHERE i < 40
),
out (key, value, unit, description, limits) AS (
  SELECT 'n_readings', printf('%d', n),           '-',
         'Number of readings in the dataset', 'int >=1' FROM r UNION ALL
  SELECT 'n_sensors',  printf('%d', ns),          '-',
         'Number of distinct sensors', 'int >=1' FROM r UNION ALL
  SELECT 'n_days',     printf('%d', nd),          '-',
         'Number of distinct sampling days', 'int >=1' FROM r UNION ALL
  SELECT 'n_replicates', rep,                     '-',
         'Readings per sensor per day (the same for every sensor-day)', 'int >=1' FROM rp UNION ALL
  SELECT 'mean',       printf('%.2f', mx),        'a.u.',
         'Mean of all readings, pooled over sensors and days', '-' FROM r UNION ALL
  SELECT 'sd',         printf('%.2f', (SELECT g FROM sq WHERE i = 40)), 'a.u.',
         'Sample standard deviation (n - 1) of all readings', '>=0' UNION ALL
  SELECT 'slope',      printf('%.3f', slope),     'a.u./day',
         'OLS slope of reading on day, pooled over sensors', '-' FROM r UNION ALL
  SELECT 'intercept',  printf('%.2f', intercept), 'a.u.',
         'OLS intercept (reading at day 0), pooled over sensors', '-' FROM r UNION ALL
  SELECT 'r_squared',  printf('%.3f', r2),        '-',
         'Coefficient of determination of the pooled OLS fit', '[0,1]' FROM r
)
SELECT key, value, unit, description, limits FROM out ORDER BY key;
