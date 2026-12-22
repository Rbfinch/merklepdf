-- fig1_summary.sql: daily mean reading per sensor, as a wide TSV for Fig. 1.
-- Input: table `readings(sensor, day, value)` imported from the dataset CSV.
-- The output is a pure function of (CSV, this file): rows are explicitly
-- ordered and every float goes through printf with a fixed precision.
.headers on
-- Not .mode tabs: since version 3.52 it puts some values in quotes.
.mode list
.separator "\t"
SELECT
  CAST(day AS INTEGER) AS day,
  printf('%.3f', avg(CASE WHEN sensor = 'alpha' THEN CAST(value AS REAL) END)) AS alpha,
  printf('%.3f', avg(CASE WHEN sensor = 'beta'  THEN CAST(value AS REAL) END)) AS beta,
  printf('%.3f', avg(CASE WHEN sensor = 'gamma' THEN CAST(value AS REAL) END)) AS gamma
FROM readings
GROUP BY CAST(day AS INTEGER)
ORDER BY CAST(day AS INTEGER);
