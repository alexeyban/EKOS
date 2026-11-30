# ekos

An embedded knowledge engine for Python: open a compiled, evidence-backed
[EKOS](https://github.com/alexeyban/EKOS) knowledge ledger and query it in-process. No server,
no Rust toolchain.

```bash
pip install ekos
```

Python 3.10+, no dependencies. **Status: provisional (RFC 0269)** — names may still change.

```python
import ekos

kb = ekos.open("path/to/workspace")          # read-only; never creates or changes a ledger
hits = kb.search("payment status", limit=10)
state = kb.get(hits[0].id)                   # the object, its relationships and its evidence
for e in state.evidence:
    print(e.path, e.line, e.fragment)

kb.impact(hits[0].id, hops=3)                # what a change to it would reach
answer = kb.query("which tables reference customers?")   # claims with evidence, no model call
kb.rdf(kinds=["Table"], format="trig").text  # from 1.8.0: part of the ledger as RDF 1.1 text
```

Knowledge enters a ledger by compiling sources. From 1.7.0 the package runs the `ekos` command
for that too (it finds the binary on `PATH`, or in `EKOS_BIN`):

```python
shop = ekos.Project.add("shop", source="~/src/shop", detect=True)
shop.compile()                               # build, recover, resolve, compile, commit
kb = shop.open()
shop.run("export", "ossie", out="model.yaml")   # any other ekos command
```

Guide: [docs/python.md](https://github.com/alexeyban/EKOS/blob/main/docs/python.md).
API reference: [docs/python-api.md](https://github.com/alexeyban/EKOS/blob/main/docs/python-api.md).
Examples: [python/examples](https://github.com/alexeyban/EKOS/tree/main/python/examples).
Build from a checkout: `uvx maturin build --release` in this directory.
