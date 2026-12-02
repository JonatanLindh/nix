"""Turn Prowlarr's indexers into services/arr's prowlarr-indexers secret.

usage: indexers-export.py INDEXERS TAGS

INDEXERS and TAGS are what Prowlarr's API returns for /api/v1/indexer and
/api/v1/tag (JSON files). Prints the JSON list that _tofu.nix reads: each
indexer with its definition and fields, and its tags by label. Fields
Prowlarr marks as private (passwords, API keys, cookies) become
sensitive_value, so OpenTofu never shows them.
"""

import json
import sys

PRIVATE = {"password", "apiKey"}


def field(f):
    value = f["value"]
    out = {"name": f["name"]}
    if f.get("privacy") in PRIVATE:
        out["sensitive_value"] = str(value)
    elif isinstance(value, bool):
        out["bool_value"] = value
    elif isinstance(value, (int, float)):
        out["number_value"] = value
    elif isinstance(value, list):
        out["set_value"] = value
    else:
        out["text_value"] = str(value)
    return out


def indexer(i, labels):
    return {
        "name": i["name"],
        "implementation": i["implementation"],
        "config_contract": i["configContract"],
        "protocol": i["protocol"],
        "app_profile_id": i["appProfileId"],
        "enable": i["enable"],
        "priority": i["priority"],
        "tags": [labels[t] for t in i.get("tags", []) if t in labels],
        # Unset ones (null) are Prowlarr's defaults. Info fields are a
        # definition's notes, which the provider never reads back.
        "fields": [field(f) for f in i["fields"] if f.get("value") is not None and f.get("type") != "info"],
    }


def main(indexers_file, tags_file):
    with open(indexers_file) as f:
        indexers = json.load(f)
    with open(tags_file) as f:
        labels = {t["id"]: t["label"] for t in json.load(f)}
    print(json.dumps([indexer(i, labels) for i in indexers], indent=2))


if __name__ == "__main__":
    if len(sys.argv) != 3:
        sys.exit(__doc__)
    main(*sys.argv[1:])
