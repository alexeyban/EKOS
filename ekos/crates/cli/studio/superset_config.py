# Superset for EKOS Studio, written by `ekos studio init` (RFC 0320 §4.2–4.3). Served at /bi/ through the EKOS
# console, which signs people in: Superset trusts X-EKOS-User / X-EKOS-Groups only with the proxy's secret. It
# listens on loopback and is never published (`ekos studio doctor` checks). Edit freely: `init` rewrites this file
# only when asked again, and keeps nothing else here.
import os

SECRET_KEY = os.environ["SUPERSET_SECRET_KEY"]
SQLALCHEMY_DATABASE_URI = "sqlite:////app/superset_home/superset.db"
WTF_CSRF_ENABLED = True
FEATURE_FLAGS = {"DASHBOARD_NATIVE_FILTERS": True}

# The EKOS package on an unmodified Superset (RFC 0319): registers nothing until its features are configured.
from ekos_superset.register import register as FLASK_APP_MUTATOR  # noqa: E402

# Policies (RFC 0318 §5.1): a connection to the EKOS SQL endpoint reads as the person's role.
if os.environ.get("EKOS_ENDPOINT_ADDRESSES"):
    from ekos_superset.endpoint import endpoint_user as DB_CONNECTION_MUTATOR  # noqa: E402

# One sign-in (RFC 0320 §4.3, P7.14).
from flask_appbuilder.security.manager import AUTH_REMOTE_USER  # noqa: E402
from ekos_superset.remote_user import EkosProxyUser  # noqa: E402
from ekos_superset.security import EkosSecurityManager  # noqa: E402

AUTH_TYPE = AUTH_REMOTE_USER
CUSTOM_SECURITY_MANAGER = EkosSecurityManager
ADDITIONAL_MIDDLEWARE = [EkosProxyUser]
AUTH_USER_REGISTRATION = True
AUTH_USER_REGISTRATION_ROLE = "Gamma"
AUTH_ROLES_MAPPING = {"bi-admins": ["Admin"], "ekos:owner": ["Admin"]}
AUTH_ROLES_SYNC_AT_LOGIN = True
RECAPTCHA_PUBLIC_KEY = ""  # Superset 6.1 reads it on every page once AUTH_USER_REGISTRATION is on
# Its cookie never meets the console's `session` (RFC 0320 §2).
SESSION_COOKIE_NAME = "ekos_bi_session"
SESSION_COOKIE_PATH = "/bi"
ENABLE_PROXY_FIX = True
