# Probe 2: the gateway and the environment

A probe of this cloud session's network and environment tools. No code changed.

## 1. The gateway

`POST` to the gateway's `/mcp` path with an empty JSON body, 15 s timeout.

- Status code: `000` (no HTTP response)
- curl exit code: `35`
- Error text: `curl: (35) Recv failure: Connection reset by peer`
- The proxy added no `[agent-proxy]` line to the output.

## 2. Control: the GitHub API

The same request to the GitHub API root.

- Status code: `400`
- curl exit code: `0`

## 3. This session's environment (`get_environment`)

- Network access mode: `limited`, with package managers and MCP servers allowed.
- Custom allowed hosts: 0.
- Environment variable names: none (`environment_variable_names` is `null`).
- Network secrets: 0.
- Scope: personal. A setup script exists. `editable_by_you` is `true`.

### Fields `get_environment` accepts

- `environment_id` (string, optional): omit it to describe this session's environment.

### Fields `update_environment` accepts

- `environment_name` (string, required)
- `applies_to` (enum, required)
- `reason` (string, required)
- `add_allowed_hosts` (string array)
- `remove_allowed_hosts` (string array)
- `network_access` (enum: `limited`, `unrestricted`)
- `allow_package_managers` (boolean)
- `allow_mcp_servers` (boolean)
- `set_environment_variables` (object, name to value)
- `unset_environment_variables` (string array)
- `setup_script` (string)
- `script_change` (enum: `adds a setup script`, `replaces the existing setup script`, `removes the setup script`)
- `new_name` (string, 1 to 64 characters)
- `new_description` (string, up to 1024 characters)

## 4. The `request_credential` tool

### Input schema

Example hostnames in the tool text are replaced with `<example host>`, per the probe rule.

```json
{
  "type": "object",
  "required": ["host", "reason"],
  "properties": {
    "host": {
      "type": "string",
      "description": "The exact hostname the credential is for, e.g. \"<example host>\". Lowercase DNS name only — no scheme, path, port, IP address or wildcard. Shown to the user in the form."
    },
    "reason": {
      "type": "string",
      "description": "One or two sentences: which request failed or which step needs the credential, and what it unblocks. The form may not show this, so say in your message, before you call, which network secret you need, for which host, and why. The secret's value is entered only in the form, never in chat. Plain text only: no URLs, links or markup (name the host instead)."
    },
    "display_name": {
      "type": "string",
      "description": "Optional short label to prefill in the form, e.g. \"Example API token\"; it names the credential in the environment's network secrets list. The user can change it. Plain text only: no URLs, links or markup."
    },
    "header_name": {
      "type": "string",
      "description": "Optional. The HTTP header the API reads the key from, e.g. \"xi-api-key\" or \"X-Api-Key\". Send it only when the user or the API's documentation says the key goes in a header other than Authorization: Bearer; leave it out otherwise. One word of letters, digits, hyphens and underscores: at most 40 characters, in at most 5 hyphen-separated parts of at most 16 characters each, and the last part must be key, apikey, token, auth, authorization, secret, credential or credentials. The form cannot save a key under any other header: for an API that reads one, the user adds the key in the environment's settings. Prefills the form; the user can change it. Not used with suggested_type \"basic\". Never put a key's value in this or any other field."
    },
    "prefix": {
      "type": "string",
      "description": "Optional. The word the API expects before the key in the header: one of Bearer, Token, Key, ApiKey, Api-Key, Bot, SSWS, Splunk or GenieKey, in any letter case. With the Authorization header it defaults to Bearer; with any other header_name it defaults to none, so pass prefix whenever the documentation shows a word before the key, Bearer included. The form cannot save a key with any other word before it: for an API that expects one, the user adds the key in the environment's settings. Not used with suggested_type \"basic\". Never put a key's value in this or any other field."
    },
    "suggested_type": {
      "type": "string",
      "enum": ["bearer", "basic"],
      "description": "Optional hint for the form's default: \"bearer\" for a token or API key sent in a header (Authorization: Bearer unless header_name and prefix say otherwise), \"basic\" for username and password."
    }
  }
}
```

### Description

> Ask the user for an API credential for a host. Ask as soon as you know the work needs a key for a host, before any call to the host fails: when the user or setup docs say a token or API key is needed, or when the work must make real calls to an API that no connector covers and you hold no key for, even if the network policy also blocks its host. Also ask when an HTTPS request fails with 401/403 for lack of credentials. Ask before you report no access or put made-up responses in the API's place. This is the preferred way to give a session access to an API that needs a token or API key, rather than asking the user to put one in an environment variable. Never ask the user to paste secrets into the chat; where you would tell them not to, call this instead. Calling this shows the user a secure form. A credential they save is stored on this session's environment, and the network proxy injects it into requests to that host from every session in that environment, including other people's sessions when the environment is shared: this session usually within a few seconds, and later sessions. Saving it also allows HTTPS requests to that host from those sessions, so do not add the host to the environment's allowed hosts for it. If get_environment is among your tools, first make the move its description calls for, unless the user asked for the credential here. If the credential will be saved on the user's Default all the same, because the session has no repository or could not be moved, say so in your message, then call this tool, and do not propose a move for a credential again in this session. If the user declined the move, call this tool only if they then ask for the credential. You never receive the value — the result only says whether a credential is now configured, and if not, why. If the call itself is denied, because the user declined or because the app they are using cannot show the form, no result comes back: do not call this again for that host, and tell them the credential can be added in the environment's settings, then retry the failing request once it has been. After `saved`, retry the failing request right away. Until the proxy picks the credential up, the request can still fail with 401/403 or with `request blocked: no rule allows host`: if it is refused again with one of those, wait about a minute and retry once more rather than change network settings. Do not wait for the proxy after a timeout or any other error. This cannot help with secrets that must exist inside the sandbox (database passwords, container registry pulls, SSH keys), GitHub (use the repository tools), or public package registries the proxy does not handle. A local key check is no reason to skip this tool. If a CLI or SDK will not start without a key and sends it in a header, give it a dummy value in the format it expects for that command, never a real one: the proxy replaces it.
