# Dataset: the synthetic sensor readings. Registered as a lineage root.
# Override with: make DATA=path/to/other.csv
DATA ?= data/sample_readings.csv

# The dataset's contract (columns, types, ranges, row count): a .schema file
# next to the CSV. bin/check-data checks it in SQLite before the CSV is
# registered, so data that breaks it never reaches a step. A dataset without
# one (DATA=other.csv with no other.schema) is registered unchecked.
DATA_SCHEMA ?= $(wildcard $(basename $(DATA)).schema)

PUBLISHED += build/data.csv
build/data.csv: $(DATA) $(DATA_SCHEMA) bin/check-data $(THIS) $(TOOLS) | $(DB)
	$(if $(DATA_SCHEMA),bin/check-data $(DATA_SCHEMA) $(DATA))
	$(CASPUT) -r -o $@ -k dataset -m text/csv $(DATA)
