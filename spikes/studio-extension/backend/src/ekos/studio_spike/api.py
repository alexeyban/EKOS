"""EKOS Studio spike (P7.2): a backend route of the extension that calls EKOS's MCP server as the signed-in person."""

import os

import requests
from flask import Response, g, request
from flask_appbuilder.api import expose, protect, safe
from superset_core.rest_api.api import RestApi
from superset_core.rest_api.decorators import api


@api(id="studio_spike_api", name="EKOS Studio spike", description="Asks EKOS about a dashboard or a chart")
class StudioSpikeAPI(RestApi):
    openapi_spec_tag = "EKOS Studio spike"
    class_permission_name = "studio_spike"

    @expose("/state", methods=("GET",))
    @protect()
    @safe
    def state(self) -> Response:
        user = getattr(g, "user", None)
        name = getattr(user, "username", None)
        call = {"jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": {"name": "ekos_status", "arguments": {}}}
        # The EKOS endpoint comes from the deployment only (`EKOS_MCP_URL`); there is no built-in address.
        url = os.environ.get("EKOS_MCP_URL")
        if not url:
            return self.response(200, result={"user": name, "error": "EKOS_MCP_URL is not set"})
        try:
            r = requests.post(
                url,
                json=call,
                headers={"Accept": "application/json", "X-EKOS-On-Behalf-Of": name or ""},
                timeout=10,
            )
            body = r.json()
            text = body["result"]["content"][0]["text"]
            ekos = {"http": r.status_code, "status": text[:200]}
        except Exception as e:  # noqa: BLE001 - a spike reports whatever went wrong
            ekos = {"error": str(e)[:200]}
        return self.response(
            200,
            result={"user": name, "object": f"{request.args.get('kind')} {request.args.get('id')}", "ekos": ekos},
        )
