# EKOS Studio spike extension (P7.2)

The minimal Superset extension built for the Phase 7 spike (`docs/plans/ekos-studio-spikes.md`). It contributes:

- a banner in `dashboard.panel`;
- a "where does this number come from" panel in `explore.panel`;
- a backend route, `/extensions/ekos/studio-spike/state`, that calls EKOS's MCP server (`ekos_status`) as the
  signed-in Superset user.

It runs on upstream Superset `master` (the dashboard and explore slots are not in 6.1.0 or 7.0.0rc3). Not a product:
the source of a measurement.

```bash
pip install apache-superset-extensions-cli        # 0.1.0
superset-extensions bundle -o ekos-studio-spike.supx   # needs npm (the spike ran it in node:22)
```

```python
# superset_config.py
FEATURE_FLAGS = {"ENABLE_EXTENSIONS": True}
EXTENSIONS_PATH = "/exts"          # the .supx goes here
```

`EKOS_MCP_URL` names the EKOS endpoint (`ekos mcp serve --http …`). `publicPath: "auto"` in `webpack.config.js`
replaces the template's fixed `/api/v1/extensions/…`, which breaks under `SUPERSET_APP_ROOT`.
