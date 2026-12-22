# Every value the checks need from the evaluation ($f) and the manifest
# ($m[0]), in one jq run: one NAME='value' shell assignment per line.
def dash: if . == null or . == "" then "-" else tostring end;
def sq: "\u0027" + (dash | gsub("\u0027"; "\u0027\u0027")) + "\u0027";
def lines: join("\n");
# Text on one line: the rows below and the results lock have one line per item,
# and Typst writes long formatted text over several.
def flat: tostring | gsub("[\t\n]"; " ");
def var($n; $v): "\($n)=\($v | tostring | @sh)";
def okhash: type == "string" and test("^[0-9a-f]{64}$");
def firstpage: group_by(.key) | map("\(.[0].key)\t\(map(.page) | min)") | lines;
. as $f | $m[0] as $man | $f.refs as $refs
| ($refs | group_by([.kind, .key, .hash]) | map(.[0] + {page: (map(.page) | min)})) as $cites
| ([$refs[] | select(.kind == "metric") | .key] | unique) as $cm
| var("nrefs"; $refs | length),
  var("pgmap"; $refs | firstpage),
  var("cpgmap"; $f.citepages | firstpage),
  var("nfig"; $f.figures),
  var("nvfig"; [$refs[] | select(.kind == "figure")] | length),
  var("allowed_keys"; $f.datasets | lines),
  var("ncites"; $cites | length),
  # One SQL VALUES row per distinct citation: ord, kind, key, ref, hash,
  # dataset_root, page, the manifest path of its ref, and the hash as a BLOB.
  var("cites_sql"; $cites | to_entries | map("(\(.key), "
    + ([.value | .kind, .key, .ref, .hash, .dataset_root, (.page | tostring),
        ($man.artifacts[(.ref // "") | tostring].path // "")] | map(sq) | join(", "))
    + ", " + (.value.hash | if okhash then "X\u0027" + . + "\u0027" else "NULL" end) + ")") | join(",\n")),
  var("cited_hashes"; [$cites[].hash | select(okhash)] | unique | lines),
  var("nclaims"; $f.claims | length),
  var("failed_claims"; $f.claims | map(select(.holds | not) | "\(.expr | flat)\t\(.values | flat)\t\(.page)") | lines),
  var("nbare"; $f.bare | length),
  var("nwords"; $f.words | length),
  var("nunb"; $f.unbacked | length),
  var("nlit"; $f.literals | length),
  var("npaths"; $f.paths | length),
  var("lint_active"; $f.lint),
  (("bare", "words", "unbacked", "paths") as $k
    | var("lint_\($k)"; $f[$k] | group_by([.page, .text]) | map("\(.[0].page)\t\(.[0].text | flat)\t\(length)") | lines)),
  var("methods"; $f.methods | group_by([.kind, .key, .path]) | map(.[0] + {page: (map(.page) | min)})
    | map([.kind, .key, .path, (.step // ""), (.action_hash // ""), (.page | tostring)] | map(dash) | @tsv) | lines),
  var("ncomp"; [$f.methods[] | select(.kind == "computed-by")] | length),
  var("nsrc"; [$f.methods[] | select(.kind == "source")] | length),
  var("citedx"; [$refs[].action_hash // "" | select(okhash)] | unique | map("X\u0027" + . + "\u0027") | join(",")),
  var("nbibs"; $f.bibs),
  var("nvbibs"; $f.vbibs),
  var("ncited"; $f.cited | length),
  var("cited_json"; $f.cited | tojson),
  var("bibhash"; [$refs[] | select(.kind == "bibliography") | .hash] | first // ""),
  var("bibfull"; $f.bibfull),
  var("limit_rows"; [($man.metrics // {}) | to_entries[] | select((.value.limits // "") != "")
    | [.key, .value.value, .value.limits, .value.source] | @tsv] | lines),
  var("nfigs"; $f.figs | length),
  var("nimages"; $f.images),
  var("unref_rows"; [$f.refd as $r | $f.figs[] | select(.label == "" or (.label as $l | $r | index($l) | not))
    | [.kind, (if .label == "" then "-" else .label end), .num, .page] | @tsv] | lines),
  var("noalt_rows"; [$f.noalt[] | . as $i
    | [.src, .page, ([$man.artifacts | to_entries[] | select(.value.cas_path == ($i.src | ltrimstr("/"))) | .key] | first // "-")]
    | @tsv] | lines),
  var("undescribed"; [$cm[] | select(($man.metrics[.].description // "") == "")] | join(" ")),
  var("cited_metrics"; $cm | tojson),
  var("ncm"; $cm | length),
  var("lock_metrics"; [$cm[] as $k | $man.metrics[$k]
    | "metric\t\($k)\t\(.value)\(if (.unit // "") != "" then " " + .unit else "" end)"] | lines),
  var("lock_figs"; [$refs[] | select(.kind == "figure")] | unique_by(.key) | map("\(.key)\t\(.hash)") | lines),
  var("lock_claims"; $f.claims | map("claim\t\(.expr | flat)\t\(if .holds then "holds" else "fails" end)") | lines),
  var("lock_literals"; $f.literals | group_by(.) | map("literal\t\(.[0] | flat)\t\(length)") | lines),
  var("mpaths"; [$f.methods[].path] | unique | lines)
