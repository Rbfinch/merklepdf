# Dataset: the synthetic sensor readings. Registered as a lineage root.
# Override with: make DATA=path/to/other.csv
DATA ?= data/sample_readings.csv

PUBLISHED += build/data.csv
build/data.csv: $(DATA) $(THIS) $(TOOLS) | $(DB)
	$(CASPUT) -r -o $@ -k dataset -m text/csv $(DATA)
