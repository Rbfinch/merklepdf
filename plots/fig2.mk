# Fig. 2: distribution per sensor. gnuplot writes the file itself, through
# cas-put's {out} placeholder (a temporary path ending in .svg).
PUBLISHED += build/fig2.svg
build/fig2.svg: build/data.csv plots/fig2.gp $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -k fig2 -m image/svg+xml -s plot:fig2 \
	  -I build/data.csv -i plots/fig2.gp -p 'gnuplot=$(GNUPLOT_V)' \
	  -- $(GNUPLOT) -e "out='{out}'" plots/fig2.gp
