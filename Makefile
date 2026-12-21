# Provenance PDF (prov-pdf): deterministic DAG orchestration.
#
# Every derived file in build/ is a relative symlink into .cas/objects/, created
# by bin/cas-put, which also logs the execution, its inputs and its output
# into provenance.db. Requires GNU make 3.81+ (macOS's /usr/bin/make is fine).
#
#   make              build data -> TSV -> SVG -> manifest -> PDF + HTML
#   make verify       consistency gate on the manuscript's <prov-ref> citations
#   make watch        rebuild + verify on every save (needs entr)
#   make watch-paper  fast loop for prose/layout edits only
#   make crate        RO-Crate package in dist/crate/
#   make test         end-to-end tests (determinism + drift detection)
#   make doctor       show tool versions, fonts and the store's hash algorithm
#   make toolchain-check     compare typst/gnuplot/fonts with toolchain.lock
#   make toolchain-commands  print install commands for the pinned toolchain
#
#   make references  snapshot DOI metadata for manuscript/references.tsv (network)
#   make references-refresh  re-fetch every DOI (new retractions, corrections)
#   make kat          known-answer tests of the analysis steps (also run by verify)
#   make accept       record the paper's current results in manuscript/paper.lock
#
# Options: CLAIM_MARKS=on (tick after each #claim in the PDF/HTML; default off)

SHELL := /bin/sh
.SUFFIXES:
.DEFAULT_GOAL := all

# A reused CAS object keeps its old mtime; judge targets by the symlink's own
# mtime instead (cas-put always replaces the link).
MAKEFLAGS += -L

export LC_ALL := C
export TZ := UTC
export SOURCE_DATE_EPOCH := 0
export PROV_DB := provenance.db
export PROV_CAS := .cas

DB     := $(PROV_DB)
CASPUT := bin/cas-put
TOOLS  := bin/cas-put bin/prov-lib.sh

# Pinned toolchain (see toolchain.lock and `bin/toolchain install-commands`).
# When .toolchain/ exists, its typst, gnuplot and fonts take precedence.
TOOLCHAIN ?= .toolchain
ifneq ($(wildcard $(TOOLCHAIN)/bin),)
export PATH := $(abspath $(TOOLCHAIN))/bin:$(PATH)
endif
# $(shell) does not see the exported PATH in GNU make < 4.4, so name the binaries.
TYPST   := $(firstword $(wildcard $(TOOLCHAIN)/bin/typst) typst)
GNUPLOT := $(firstword $(wildcard $(TOOLCHAIN)/bin/gnuplot) gnuplot)

# Tool fingerprints; they become part of each step's action hash.
SQLITE_V  := $(shell sqlite3 --version 2>/dev/null | cut -d' ' -f1)
GNUPLOT_V := $(shell $(GNUPLOT) --version 2>/dev/null)
TYPST_V   := $(shell $(TYPST) --version 2>/dev/null)

# The SVG labels use DejaVu Sans; body text uses fonts embedded in Typst.
# System fonts are ignored, so a different machine's font fallback cannot
# change the output. The toolchain's upstream DejaVu files come first:
# distro packages of the same version are rebuilt and differ in bytes.
# Override with: make FONT_DIR=/path/to/dejavu
ifeq ($(origin FONT_DIR),undefined)
FONT_DIR := $(shell for d in $(TOOLCHAIN)/fonts/dejavu* \
  /usr/share/fonts/truetype/dejavu /usr/share/fonts/dejavu \
  /usr/share/fonts/TTF /usr/share/fonts/truetype /usr/local/share/fonts \
  /opt/homebrew/share/fonts /Library/Fonts; do \
  [ -f "$$d/DejaVuSans.ttf" ] && { echo "$$d"; break; }; done)
endif

# Fingerprint of the font file (POSIX cksum: CRC and size), recorded per step.
FONT_ID := $(if $(FONT_DIR),$(shell cksum < $(FONT_DIR)/DejaVuSans.ttf),none)

# Paper options. CLAIM_MARKS=on puts a tick after each #claim (a cross if it
# fails) and a legend in the footer; off (default) leaves claims unmarked.
# The option is part of the typst argv, so each setting is its own cached
# action: switching back and forth reuses the stored PDF without recompiling.
CLAIM_MARKS ?= off
ifeq ($(filter on off,$(CLAIM_MARKS)),)
$(error CLAIM_MARKS must be on or off, not '$(CLAIM_MARKS)')
endif

TYPST_FLAGS := --root . --ignore-system-fonts $(if $(FONT_DIR),--font-path $(FONT_DIR)) \
               --creation-timestamp $(SOURCE_DATE_EPOCH) --input claim-marks=$(CLAIM_MARKS)

# Helper for SQL steps: run a query file (on stdin) against the dataset CSV.
SQLQ := sqlite3 -batch -bail -cmd '.import --csv build/data.csv readings' :memory:

PAPER_SRC := manuscript/paper.typ manuscript/prov.typ manuscript/style.css

# Build-time checks (data contract, reference list, manifest, a failing step)
# record their findings here; `make verify` clears it, runs the build, and
# puts them in build/verify.json with its own, so an agent reads one report.
export PROV_FINDINGS := build/findings

# Outputs published in build/provenance.json. Each step rule appends its
# keyed outputs here; the manifest, the paper prerequisites and the paper's
# declared inputs are all derived from this one list.
PUBLISHED :=
# Published TSVs whose key<TAB>value rows become #metric() values.
METRICS :=

.PHONY: all manifest references references-refresh kat verify accept crate test doctor toolchain-check toolchain-commands clean distclean

all: build/paper.pdf build/paper.html

# --- Store -------------------------------------------------------------------
$(DB): schema/init.sql
	sqlite3 -batch -bail $(DB) < schema/init.sql > /dev/null
	@touch $(DB)

# --- Steps -------------------------------------------------------------------
# Every analysis step lives in a small rule file next to its script:
# data/*.mk, queries/*.mk, plots/*.mk and analysis/*.mk. A rule file appends
# its keyed outputs to PUBLISHED (and metric tables to METRICS) and defines
# one rule that runs $(CASPUT). Adding a step means adding one .mk file; see
# plots/fig2.mk. In a rule's prerequisites, $(THIS) is the rule file itself,
# so editing it re-runs the step.
STEP_DIRS  := $(wildcard data queries plots analysis)
STEP_FILES := $(sort $(wildcard $(addsuffix /*.mk,$(STEP_DIRS))))
THIS = $(lastword $(MAKEFILE_LIST))
include $(STEP_FILES)

# --- Verified bibliography -------------------------------------------------------
# With manuscript/references.tsv (key, DOI, expected first author, year), the
# bibliography is generated from DOI registry metadata snapshotted in
# manuscript/references.json. `make references` refreshes the snapshot (the
# only step that needs the network); the build itself stays offline.
REFS_TSV  := manuscript/references.tsv
REFS_SNAP := manuscript/references.json
ifneq ($(wildcard $(REFS_TSV)),)
PUBLISHED += build/references.yml
# The snapshot is a source file, so it has no rule (one would also run under
# make -B); when it is missing, the recipe says to run `make references`.
build/references.yml: $(REFS_TSV) $(wildcard $(REFS_SNAP)) bin/make-bibliography bin/prov-lib.sh $(TOOLS) | $(DB)
	@[ -f $(REFS_SNAP) ] || { echo "ERROR: $(REFS_SNAP) is missing; run 'make references' (needs access to doi.org)" >&2; exit 1; }
	$(CASPUT) -o $@ -k references -m application/yaml -s bib:references \
	  -i $(REFS_TSV) -i $(REFS_SNAP) -i bin/make-bibliography -- bin/make-bibliography $(REFS_TSV) $(REFS_SNAP)
endif

references:
	bin/fetch-references $(REFS_TSV) $(REFS_SNAP)

# Re-fetch every DOI: picks up retractions and corrections published since.
references-refresh:
	bin/fetch-references -f $(REFS_TSV) $(REFS_SNAP)

# build/.published records the PUBLISHED and METRICS lists. It is rewritten
# (at parse time, so `make -q` stays accurate) only when a list changes, for
# example when a rule file is added or removed; the manifest depends on it.
PUB_SIG := $(sort $(PUBLISHED)) | $(sort $(METRICS))
_pub := $(shell mkdir -p build && printf '%s\n' '$(PUB_SIG)' | cmp -s - build/.published || \
          printf '%s\n' '$(PUB_SIG)' > build/.published)

# build/.options records the paper options the same way, so changing one
# (make CLAIM_MARKS=on) rebuilds the paper although no file changed.
OPT_SIG := claim-marks=$(CLAIM_MARKS)
_opt := $(shell printf '%s\n' '$(OPT_SIG)' | cmp -s - build/.options || \
          printf '%s\n' '$(OPT_SIG)' > build/.options)

# --- Manifest ----------------------------------------------------------------
# The paper reads its published inputs through the manifest, so they are
# declared as inputs of the typst steps too (this keeps the lineage connected).
PAPER_IN := $(addprefix -i ,$(PAPER_SRC) build/provenance.json $(PUBLISHED))

build/provenance.json: $(PUBLISHED) build/.published bin/emit-manifest bin/prov-lib.sh | $(DB)
	bin/emit-manifest -o $@ $(addprefix -M ,$(METRICS)) $(PUBLISHED)

# Re-emit the manifest from the current refs without rebuilding anything.
manifest: | $(DB)
	bin/emit-manifest -o build/provenance.json $(addprefix -M ,$(METRICS)) $(PUBLISHED)

# --- Manuscript --------------------------------------------------------------
build/paper.pdf: $(PAPER_SRC) build/provenance.json build/.options $(PUBLISHED) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -s typst:pdf -m application/pdf $(PAPER_IN) -p 'typst=$(TYPST_V)' -p 'fonts=$(FONT_ID)' \
	  -- typst compile $(TYPST_FLAGS) --format pdf manuscript/paper.typ -

build/paper.html: $(PAPER_SRC) build/provenance.json build/.options $(PUBLISHED) $(TOOLS) | $(DB)
	$(CASPUT) -o $@ -s typst:html -m text/html $(PAPER_IN) -p 'typst=$(TYPST_V)' -p 'fonts=$(FONT_ID)' \
	  -- typst compile $(TYPST_FLAGS) --features html --format html manuscript/paper.typ -

# --- Known-answer tests ------------------------------------------------------------
# Each kat/<name>/ runs these Make rules on a fixture dataset in a throwaway
# copy and checks the results against hand-worked answers and the awk oracle
# (kat/oracle.awk); see bin/kat. Rerun whenever a step, script or fixture changes.
KAT_DIRS := $(sort $(dir $(wildcard kat/*/metrics.tsv kat/*/files)))
KAT_DEPS := $(wildcard kat/*.awk kat/*/* kat/*/files/*) $(STEP_FILES) \
            $(wildcard $(addsuffix /*,$(STEP_DIRS))) $(DATA) Makefile schema/init.sql \
            bin/kat bin/cas-put bin/prov-lib.sh
build/kat.json: $(KAT_DEPS)
	KAT_DATA='$(DATA)' bin/kat -o $@ $(KAT_DIRS)

kat: build/kat.json

# Print a variable (bin/kat uses print-METRICS).
print-%:
	@echo '$($*)'

# --- Consistency gate ----------------------------------------------------------
# The paper's results lock (manuscript/paper.lock) must exist and match
# (PROV_LOCK=require); `make accept` records the current results in it.
PROV_LOCK ?= require
# verify runs the build itself, so that a failure at any stage (a dataset
# that breaks its contract, a wrong reference, a failing step) still ends in
# build/verify.json, with a finding saying what to fix.
verify:
	@rm -rf build/findings build/.build-status
	@mkdir -p build
	@{ { $(MAKE) --no-print-directory all build/kat.json; echo $$? > build/.build-status; } 2>&1 | tee build/build.log; }
	@if [ "$$(cat build/.build-status)" = 0 ]; then \
	  echo "PROV_LOCK='$(PROV_LOCK)' bin/verify-manuscript --json=build/verify.json --findings=build/findings manuscript/paper.typ"; \
	  PROV_LOCK='$(PROV_LOCK)' bin/verify-manuscript --json=build/verify.json --findings=build/findings manuscript/paper.typ; \
	else \
	  echo "verify: the build failed; writing its findings to build/verify.json" >&2; \
	  bin/verify-manuscript --json=build/verify.json --findings=build/findings --build-log=build/build.log manuscript/paper.typ; \
	fi

accept: all build/kat.json | $(DB)
	PROV_LOCK=update bin/verify-manuscript --json=build/verify.json manuscript/paper.typ

# --- File watching (entr) ------------------------------------------------------
WATCH_DIRS := $(sort schema manuscript bin $(STEP_DIRS) $(wildcard kat))
ENTR_HINT := install entr: apt install entr | apk add entr | brew install entr | https://eradman.com/entrproject/

.PHONY: watch watch-paper

# Full DAG incremental watch: rebuilds data, plots, manifest, PDF/HTML, and runs verify on save
watch:
	@command -v entr >/dev/null 2>&1 || { echo "ERROR: 'entr' not found in PATH ($(ENTR_HINT))" >&2; exit 1; }
	@while true; do \
		find $(WATCH_DIRS) Makefile -type f | sort | entr -c -d $(MAKE) all verify; \
		rc=$$?; \
		[ $$rc -eq 2 ] || exit $$rc; \
	done

# Fast manuscript-only watch: skips compute steps when editing prose, CSS, or Typst layout
watch-paper: build/provenance.json
	@command -v entr >/dev/null 2>&1 || { echo "ERROR: 'entr' not found in PATH ($(ENTR_HINT))" >&2; exit 1; }
	@while true; do \
		find manuscript build/provenance.json Makefile -type f | sort | entr -c -d $(MAKE) build/paper.pdf build/paper.html verify; \
		rc=$$?; \
		[ $$rc -eq 2 ] || exit $$rc; \
	done

# --- Packaging -----------------------------------------------------------------
crate: all
	CRATE_DIRS='$(WATCH_DIRS)' bin/build-crate dist/crate

# --- Housekeeping --------------------------------------------------------------
test:
	sh tests/test_e2e.sh

doctor:
	@for t in sh make sqlite3 jq gnuplot typst entr pdffonts b3sum sha256sum shasum; do \
	  if command -v $$t >/dev/null 2>&1; then printf '  %-10s %s\n' $$t "$$(command -v $$t)"; \
	  else printf '  %-10s MISSING\n' $$t; fi; done
	@echo "  sqlite3    $(SQLITE_V)"; echo "  gnuplot    $(GNUPLOT_V)"; echo "  typst      $(TYPST_V)"
	@echo "  font dir   $(if $(FONT_DIR),$(FONT_DIR),NOT FOUND: install DejaVu fonts or set FONT_DIR)"
	@if [ -f $(DB) ]; then echo "  hash algo  $$(sqlite3 $(DB) "SELECT value FROM meta WHERE key='hash_algo'")"; \
	  else echo "  hash algo  (no store yet: b3sum -> blake3, else sha256; override with PROV_HASH)"; fi
	@echo "pinned toolchain (toolchain.lock):"; FONT_DIR='$(FONT_DIR)' TOOLCHAIN='$(TOOLCHAIN)' bin/toolchain check || true
	@missing=; for t in sqlite3 jq gnuplot typst; do command -v $$t >/dev/null 2>&1 || missing="$$missing $$t"; done; \
	  if [ -n "$$missing" ]; then echo "required tools missing:$$missing" >&2; exit 1; fi

toolchain-check:
	@FONT_DIR='$(FONT_DIR)' TOOLCHAIN='$(TOOLCHAIN)' bin/toolchain check

toolchain-commands:
	@bin/toolchain install-commands

clean:
	rm -rf build dist

distclean: clean
	rm -rf .cas $(DB) $(DB)-wal $(DB)-shm
