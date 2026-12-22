# Scalar statistics cited inline with #metric().
PUBLISHED += build/summary_stats.tsv
METRICS += build/summary_stats.tsv
build/summary_stats.tsv: build/data.csv queries/summary_stats.sql $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k summary_stats -m text/tab-separated-values -s query:summary_stats \
	  -i build/data.csv -I queries/summary_stats.sql -p 'sqlite3=$(SQLITE_V)' -- $(SQLQ)
