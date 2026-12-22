# merklepdf

Builds a paper from data with [Typst](https://typst.app), as PDF and HTML, and
refuses it when a number, a figure or a statement about the analysis does not
match what was computed. Every value can be traced to its data and commands.

```sh
cargo install --locked merklepdf   # installs the command mpdf
mpdf init my-paper
cd my-paper
mpdf accept                        # builds the paper and locks its results
mpdf verify
```

- **`--locked` matters.** It uses the versions of all packages that were tested.
- **Also needed:** the `typst` program, version 0.15.1, and what your steps use. The
  example uses `awk` and `gnuplot`. `bin/toolchain` in the new paper prints how to install them.
- **Linux and macOS only.** Compiling takes some minutes and needs a C compiler. There
  are also [finished programs](https://github.com/Rbfinch/merklepdf/releases).
- **Only the command `mpdf` is supported.** The library is there for the command and
  its tests, and may change in any version.

The [documentation](https://github.com/Rbfinch/merklepdf#readme) and the
[changes](https://github.com/Rbfinch/merklepdf/blob/main/CHANGELOG.md) are on GitHub.

Licence: MIT or Apache-2.0, at your choice. The files that `mpdf init` writes are
under MIT-0.
