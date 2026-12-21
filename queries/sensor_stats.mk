# Per-sensor slope and range (metrics table) behind the paper's #claim() tests.
PUBLISHED += build/sensor_stats.tsv
METRICS += build/sensor_stats.tsv
build/sensor_stats.tsv: build/data.csv queries/sensor_stats.sql $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k sensor_stats -m text/tab-separated-values -s query:sensor_stats \
	  -i build/data.csv -I queries/sensor_stats.sql -p 'sqlite3=$(SQLITE_V)' -- $(SQLQ)
