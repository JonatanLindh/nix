# How the arr stack is wired together, as OpenTofu configuration (JSON, as
# main.tf.json) for devopsarr's providers, applied by the arr-wiring unit.
# What's declared here is set in Sonarr, Radarr and Prowlarr, and the same
# kind of thing made by hand (another download client, root folder, proxy,
# app or indexer) is left alone: only what it created is ever changed or
# removed.
#
# The indexers aren't in this repository at all (it's public): they're
# secrets/arr.yaml's prowlarr-indexers, a JSON list of prowlarr_indexer
# resources (`just arr-indexers-export` writes it from what Prowlarr has),
# whose `tags` are labels (the proxies' below, or any other, made as needed).
{
  lib,
  ports,
  media,
  withVpn,
  arrNs,
  secret,
}:
let
  key = name: "\${trimspace(file(\"${secret name}\"))}";
  localhost = port: "http://localhost:${toString port}";
  # The host, as Prowlarr and Decypharr (in `arr`) see it
  fromProwlarr = port: "http://${arrNs.host}:${toString port}";
  fromDecypharr = port: "http://${arrNs.host}:${toString port}";

  qbittorrent = {
    implementation = "QBittorrent";
    config_contract = "QBittorrentSettings";
    protocol = "torrent";
    enable = true;
    host = "localhost";
    remove_completed_downloads = true;
    remove_failed_downloads = true;
  };
  # Sonarr's and Radarr's download clients: qBittorrent through the VPN
  # first, with Decypharr (TorBox) for when it's down
  downloadClients =
    app: category:
    lib.optionalAttrs withVpn {
      qbittorrent = qbittorrent // {
        name = "qBittorrent";
        priority = 1;
        port = ports.qbittorrent;
        api_key = key "qbittorrent-api-key";
        ${category} = if app == "sonarr" then "tv-sonarr" else "radarr";
      };
    }
    // {
      decypharr = qbittorrent // {
        name = "Decypharr";
        priority = if withVpn then 2 else 1;
        port = ports.decypharr;
        # Decypharr registers the Arr from these: its address as Decypharr
        # sees it, and its API key
        username = fromDecypharr ports.${app};
        password = key "${app}-api-key";
        ${category} = app;
      };
    };
  # Jellyfin rescans what was imported, renamed or deleted
  jellyfin = {
    name = "Jellyfin";
    host = "localhost";
    port = 8096;
    api_key = key "jellyfin-api-key";
    update_library = true;
    on_download = true;
    on_upgrade = true;
    on_rename = true;
  };

  tag = label: "\${prowlarr_tag.proxy[\"${label}\"].id}";
in
{
  terraform.required_providers = lib.genAttrs [ "sonarr" "radarr" "prowlarr" ] (p: {
    source = "devopsarr/${p}";
  });

  provider = {
    sonarr = {
      url = localhost ports.sonarr;
      api_key = key "sonarr-api-key";
    };
    radarr = {
      url = localhost ports.radarr;
      api_key = key "radarr-api-key";
    };
    prowlarr = {
      url = localhost ports.prowlarr;
      api_key = key "prowlarr-api-key";
    };
  };

  locals.indexers = "\${jsondecode(file(\"${secret "prowlarr-indexers"}\"))}";

  resource = {
    sonarr_root_folder.shows.path = "${media}/shows";
    radarr_root_folder.movies.path = "${media}/movies";

    sonarr_download_client = downloadClients "sonarr" "tv_category";
    radarr_download_client = downloadClients "radarr" "movie_category";

    sonarr_notification_emby.jellyfin = jellyfin // {
      on_series_delete = true;
      on_episode_file_delete = true;
      on_episode_file_delete_for_upgrade = true;
    };
    radarr_notification_emby.jellyfin = jellyfin // {
      on_movie_delete = true;
      on_movie_file_delete = true;
      on_movie_file_delete_for_upgrade = true;
    };

    # The proxies' tags, and any other the indexers carry
    prowlarr_tag.proxy = {
      for_each = "\${toset(concat([\"trawl\"], flatten([ for i in local.indexers : try(i.tags, []) ])))}";
      label = "\${each.key}";
    };

    # Trawl, as a FlareSolverr, for indexers behind Cloudflare challenges
    # (tagged trawl); in Prowlarr's namespace
    prowlarr_indexer_proxy_flaresolverr.trawl = {
      name = "Trawl";
      host = "http://127.0.0.1:${toString ports.trawl}/";
      request_timeout = 120;
      tags = [ (tag "trawl") ];
    };

    # Prowlarr fills each app's indexers (fullSync: and keeps them as it has
    # them)
    prowlarr_application_sonarr.sonarr = {
      name = "Sonarr";
      sync_level = "fullSync";
      prowlarr_url = localhost ports.prowlarr;
      base_url = fromProwlarr ports.sonarr;
      api_key = key "sonarr-api-key";
    };
    prowlarr_application_radarr.radarr = {
      name = "Radarr";
      sync_level = "fullSync";
      prowlarr_url = localhost ports.prowlarr;
      base_url = fromProwlarr ports.radarr;
      api_key = key "radarr-api-key";
    };
    # Chaptarr, a Readarr fork, takes Readarr's sync
    prowlarr_application_readarr.chaptarr = {
      name = "Chaptarr";
      sync_level = "fullSync";
      prowlarr_url = localhost ports.prowlarr;
      base_url = fromProwlarr ports.chaptarr;
      api_key = key "chaptarr-api-key";
    };

    prowlarr_indexer.indexer = {
      for_each = "\${{ for i in local.indexers : i.name => i }}";
      name = "\${each.value.name}";
      implementation = "\${each.value.implementation}";
      config_contract = "\${each.value.config_contract}";
      protocol = "\${each.value.protocol}";
      app_profile_id = "\${try(each.value.app_profile_id, 1)}";
      enable = "\${try(each.value.enable, true)}";
      priority = "\${try(each.value.priority, 25)}";
      tags = "\${[ for t in try(each.value.tags, []) : prowlarr_tag.proxy[t].id ]}";
      # Not the definitions' notes (info…, Prowlarr's "info" fields): the
      # provider never reads them back, so they'd never match
      fields = "\${[ for f in each.value.fields : f if !startswith(f.name, \"info\") ]}";
      # Prowlarr tests an indexer as it's added: through its proxy, if it has one
      depends_on = [ "prowlarr_indexer_proxy_flaresolverr.trawl" ];
    };
  };
}
