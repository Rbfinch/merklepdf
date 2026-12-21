# Fig. 1: daily means per sensor (TSV on stdin -> SVG on stdout).
PUBLISHED += build/fig1.svg
build/fig1.svg: build/fig1.tsv plots/fig1.gp $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k fig1 -m image/svg+xml -s plot:fig1 \
	  -I build/fig1.tsv -i plots/fig1.gp -p 'gnuplot=$(GNUPLOT_V)' -- $(GNUPLOT) plots/fig1.gp
