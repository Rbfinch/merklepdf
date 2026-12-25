## [GATE-ID] <Short Imperative Summary of Single Change>
* **Scope:** `<file_path or manuscript_section>` (e.g., `src/solver.c:L42-L68` or `manuscript/03_methods.tex#sec:stability`)
* **Artifact Type:** `[ Derivation | Code | Simulation | Data Transform | Manuscript Prose | Citation ]`

### 1. The Delta (What Changed)
* **Before:** <1–2 sentences describing the previous state or open gap>
* **After:** <1–2 sentences describing the exact new step, equation, or paragraph>
* **Diff / Patch:**
  ```diff
  - old equation, code, or manuscript sentence
  + new equation, code, or manuscript sentence
  ```

### 2. Epistemic Justification (Why It Holds)
* **Core Mechanism / Argument:** <Plain-language explanation of the logic or physical/mathematical principle>
* **New Assumptions / Boundary Conditions:** <Explicit list of any constraints introduced, or "None">
* **Lineage / Citations:** <Specific papers, theorems, or upstream scripts relied upon, with verification status `[Verified | Needs Human Check]`>

### 3. Deterministic Verification (How It Was Checked)
* **Automated Checks Run:** <e.g., unit test pass, dimensional analysis, compiler flags, bibtex key lookup>
* **Invariant / Sanity Check:** <e.g., "Conserves mass to 1e-12", "Reduces to known linear limit when alpha=0">

### 4. Human Sign-Off Prompt ("Talk Test" Check)
* **Key Question for Reviewer:** <One targeted question highlighting the single subtlest point or potential failure mode for the human to inspect>
* **Status:** `[ ] Approved by Human` | `[ ] Rejected / Revise`
