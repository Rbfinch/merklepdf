# Short names for the commands of prov-pdf, which does all the work. The steps
# of the pipeline are in prov.toml. Nothing here is needed: `make verify` is
# `prov-pdf verify`.
#
#   make              build everything: data, figures, manifest, PDF and HTML
#   make verify       build, run the known-answer tests and check the paper
#   make accept       record the paper's current results in manuscript/paper.lock
#   make watch        show a draft and check it after every save (also: preview)
#   make kat          known-answer tests of the analysis steps (also in verify)
#   make references   ask doi.org about new references (needs the network)
#   make references-refresh  ask again about all (new retractions, corrections)
#   make crate        RO-Crate package in dist/crate/
#   make audit        check the record with the independent script bin/audit
#   make test         end-to-end tests
#   make doctor       show the tools, the fonts and the store's hash
#   make toolchain-check     compare typst, gnuplot and fonts with toolchain.lock
#   make toolchain-commands  print install commands for the pinned toolchain
#   make clean        remove build/ and dist/
#   make distclean    remove the provenance store too
#
# Options: CLAIM_MARKS=on (a tick after each #claim in the paper; default off)
#          JOBS=N (steps at once; default: the number of CPUs)
#          DATA=FILE (another file for the first dataset)
#          PROV_RS=PATH (the program, when it is not found below)

# The program: built here, or installed.
PROV_RS ?= $(or $(wildcard rust/target/release/prov-pdf),$(shell command -v prov-pdf 2>/dev/null))
CLAIM_MARKS ?= off
OPTIONS = $(if $(JOBS),-j $(JOBS)) $(if $(DATA),--data '$(DATA)') $(if $(filter on,$(CLAIM_MARKS)),--claim-marks)

# Settings of earlier versions, which must not be ignored in silence.
OLD_RULES := $(wildcard data/*.mk queries/*.mk plots/*.mk analysis/*.mk)
wrong = $(if $(filter-out rust,$(ENGINE) $(GATE)),\
  $(error ENGINE=sh and GATE=sh are gone: prov-pdf runs every step and check now))$(if $(OLD_RULES),\
  $(error $(OLD_RULES): steps are described in prov.toml now; see "Converting a project" in rust/PORT.md))$(if $(filter on off,$(CLAIM_MARKS)),,\
  $(error CLAIM_MARKS must be on or off, not '$(CLAIM_MARKS)'))
PROV = $(wrong)$(if $(wildcard $(PROV_RS)),$(PROV_RS),\
  $(error no prov-pdf program$(if $(PROV_RS), at $(PROV_RS)). Build it with: (cd rust && cargo build --release)))

.PHONY: all verify accept watch watch-paper preview kat references references-refresh \
        crate audit test doctor toolchain-check toolchain-commands clean distclean
# prov-pdf runs steps in parallel itself. The goals of one command take turns.
.NOTPARALLEL:

all:
	$(PROV) build $(OPTIONS)

verify accept:
	$(PROV) $@ $(OPTIONS)

watch watch-paper preview:
	$(PROV) watch $(OPTIONS)

kat:
	$(PROV) kat

references:
	$(PROV) references

references-refresh:
	$(PROV) references --refresh

crate:
	$(PROV) crate $(OPTIONS)

# One output and what it needs, such as `make build/fig1.svg`.
build/%: FORCE
	$(PROV) build $(OPTIONS) $@
FORCE:

audit:
	bin/audit

test:
	PROV_RS='$(abspath $(PROV))' sh tests/test_e2e.sh

doctor:
	@echo "  prov-pdf   $(or $(wildcard $(PROV_RS)),MISSING: build it with (cd rust && cargo build --release))"
	@for t in $(TOOLS); do \
	  if command -v $$t >/dev/null 2>&1; then printf '  %-10s %s\n' $$t "$$(command -v $$t)"; \
	  else printf '  %-10s MISSING\n' $$t; fi; done
	@if [ -f provenance.db ]; then echo "  hash       $$(sqlite3 provenance.db "SELECT value FROM meta WHERE key='hash_algo'")"; \
	  else echo "  hash       (no store yet: blake3, or PROV_HASH=sha256)"; fi
	@echo "pinned toolchain (toolchain.lock):"; bin/toolchain check || true
# typst makes the paper, the sample's steps use sqlite3 and gnuplot, verify
# lists the PDF's fonts with pdffonts, and bin/audit needs sqlite3 and b3sum.
TOOLS := typst gnuplot sqlite3 pdffonts b3sum

toolchain-check:
	@bin/toolchain check

toolchain-commands:
	@bin/toolchain install-commands

clean:
	rm -rf build dist

distclean: clean
	rm -rf .cas provenance.db provenance.db-wal provenance.db-shm
