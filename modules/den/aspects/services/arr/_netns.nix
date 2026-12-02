# Network namespaces for the arr aspect (default.nix imports this; the
# leading _ keeps import-tree from loading it as a module).
#
# A namespace `ns` = { name; veth; host; inside; }: a veth pair with the
# host's end at `host` and the namespace's (eth0) at `inside`, both in one
# /30. What else it routes is up to `extraStart`.
{ lib, pkgs }:
let
  ip = lib.getExe' pkgs.iproute2 "ip";
in
{
  inherit ip;

  # The namespace's unit; `extraStart` runs once the veth pair is up
  unit = ns: extraStart: {
    description = "Network namespace ${ns.name}";
    before = [ "network.target" ];
    wantedBy = [ "multi-user.target" ];
    serviceConfig = {
      Type = "oneshot";
      RemainAfterExit = true;
      ExecStartPre = "-${ip} netns delete ${ns.name}";
      ExecStart = [
        "${ip} netns add ${ns.name}"
        "${ip} link add ${ns.veth} type veth peer name eth0 netns ${ns.name}"
        "${ip} addr add ${ns.host}/30 dev ${ns.veth}"
        "${ip} link set ${ns.veth} up"
        "${ip} -n ${ns.name} link set lo up"
        "${ip} -n ${ns.name} addr add ${ns.inside}/30 dev eth0"
        "${ip} -n ${ns.name} link set eth0 up"
      ]
      ++ extraStart;
      # Deleting the namespace deletes what's in it, the veth pair too
      ExecStop = "${ip} netns delete ${ns.name}";
    };
  };

  # A service inside the namespace: stopped and restarted with it, resolving
  # through its resolv.conf. Without the host's nscd: glibc would resolve
  # through it, outside the namespace.
  join = ns: {
    bindsTo = [ "netns-${ns.name}.service" ];
    partOf = [ "netns-${ns.name}.service" ];
    after = [ "netns-${ns.name}.service" ];
    serviceConfig = {
      NetworkNamespacePath = "/run/netns/${ns.name}";
      BindReadOnlyPaths = [ "/etc/netns/${ns.name}/resolv.conf:/etc/resolv.conf" ];
      InaccessiblePaths = [ "-/run/nscd" ];
    };
  };

  # A port on the host, proxied to the same port inside (socket-activated):
  # { services.<name>-proxy; sockets.<name>-proxy; }, with `sandbox` for the
  # proxy's own unit
  proxy = ns: sandbox: name: port: {
    services."${name}-proxy" = {
      description = "${name}, proxied from the host into its namespace";
      # Only while it runs, never starting it: a connection during a switch
      # would otherwise start it, and with it the namespace, cancelling the
      # namespace's restart (so it kept its old tunnel). Stopped with it.
      requisite = [ "${name}.service" ];
      partOf = [ "${name}.service" ];
      after = [ "${name}.service" ];
      serviceConfig = sandbox // {
        ExecStart = "${pkgs.systemd}/lib/systemd/systemd-socket-proxyd ${ns.inside}:${toString port}";
        DynamicUser = true;
        MemoryDenyWriteExecute = true;
        ProcSubset = "pid";
        SystemCallFilter = sandbox.SystemCallFilter ++ [ "~@resources" ];
      };
    };
    sockets."${name}-proxy" = {
      # Also with the service: connections while it was down failed the
      # socket (its trigger limit), and its next start brings it back
      wantedBy = [
        "sockets.target"
        "${name}.service"
      ];
      listenStreams = [ (toString port) ];
    };
  };
}
