# Local Monsti documentation retrieval

A small, offline **developer tool**, not an application runtime feature. It
implements the Monsti ICM context lookup with deterministic lexical BM25
ranking (Python 3 standard library only). It is not a vector index, semantic
model, LLM or network service. Nothing is sent outside the local checkout.

From the Monsti repository root:

```sh
python3 knowledge/query.py --check
python3 knowledge/query.py "growth thresholds and unfolding" --limit 3
python3 knowledge/query.py "drag menu wayland" --limit 3 --json
python3 knowledge/query.py "assets health growth clips" --limit 3
python3 -m unittest discover -s knowledge -p 'test_*.py'
```

Each result contains a repository-relative `path`, Markdown heading trail,
short source `excerpt` (up to 800 characters) and lexical `score` (a small
preference for authoritative specs breaks close ties). Read the
cited authoritative component/spec when working. Do not treat rank or a
retrieved excerpt as a new requirement. Unrelated keywords yield no results.

`index.json` lists the eight reviewed scope/agent instructions, product and
core specs, component contexts and public artwork documentation. The command
rebuilds the in-memory chunks on each query, so edits are reflected immediately;
no cache, service or embedding generation is installed. `--check` requires
exact completeness against the reviewed allowlist in `query.py`. If another
public context/spec is intentionally added, update both together and add a
regression test. The tool rejects paths outside that list, symbolic links,
non-regular/oversize files, malformed index entries and duplicate paths.

The corpus never scans the home directory, user state, credentials, other
projects, logs, source blobs or asset packs; only the declared Markdown
documents. The Linux app has no Python or retrieval dependency.
