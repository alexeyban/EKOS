# ekos-bin

The `ekos` command — [EKOS](https://github.com/alexeyban/EKOS), a compiler for enterprise
knowledge — packaged as a wheel, so a Python environment gets it without a separate install:

```bash
pip install ekos ekos-bin    # the Python package and this binary
ekos --version
```

It is what `ekos.Project` and `ekos.Cli` run:

```python
import ekos

shop = ekos.Project.add("shop", source="~/src/shop", detect=True)
shop.compile()                       # build, recover, resolve, compile, commit
kb = shop.open()                     # read what was compiled, in this process
```

The same binary as the release archives and `install.sh`, default features. Guide:
[docs/python.md](https://github.com/alexeyban/EKOS/blob/main/docs/python.md).
