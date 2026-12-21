# Daily mean per sensor (wide TSV) for Fig. 1.
PUBLISHED += build/fig1.tsv
build/fig1.tsv: build/data.csv queries/fig1_summary.sql $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k fig1_data -m text/tab-separated-values -s query:fig1_summary \
	  -i build/data.csv -I queries/fig1_summary.sql -p 'sqlite3=$(SQLITE_V)' -- $(SQLQ)
