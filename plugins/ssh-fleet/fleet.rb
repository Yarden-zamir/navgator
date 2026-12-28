# One request per process. All network access is explicit.
require "json"
require "open3"
require "shellwords"

def send_answer(answer)
  puts JSON.generate(answer)
end

# An IPv6 address is a name too. A dash at the start would be an option of ssh.
HOST = /\A[a-zA-Z0-9_:][a-zA-Z0-9_.:-]*\z/

def host_name(value)
  raise "Expected a literal SSH host alias" unless HOST.match?(value)
  value
end

def inventory_row(line)
  env, host, *services = line.split
  raise "Expected ENVIRONMENT HOST [SERVICE ...]" unless env && host
  host_name(host)
  ([env] + services).each do |word|
    raise "Invalid environment or service" unless /\A[\w.-]+\z/.match?(word)
  end
  [env, host, services]
end

# One odd line, such as a quote without its end, hides no other host.
def words(text)
  Shellwords.split(text)
rescue ArgumentError
  text.split
end

def scan(inventory)
  hosts = {}
  config = File.expand_path("~/.ssh/config")
  if File.exist?(config)
    File.foreach(config) do |line|
      aliases = line.sub(/#.*/, "").match(/^\s*Host(?:\s*=\s*|\s+)(.*)/i)
      next unless aliases
      words(aliases[1]).each do |name|
        # Patterns, and names that nobody can pass to ssh safely.
        next unless HOST.match?(name)
        hosts[name] = ["ssh", []]
      end
    end
  end
  if inventory
    File.foreach(inventory) do |line|
      line = line.sub(/#.*/, "").strip
      next if line.empty?
      env, host, services = inventory_row(line)
      hosts[host] = [env, services]
    end
  end
  items = {}
  hosts.each do |host, (env, services)|
    group = "ssh:env/#{env}"
    id = "ssh:#{host}"
    facts = {host: host, environment: env}
    items[group] = {id: group, name: env, kind: "environment"}
    items[id] = {id: id, parent: group, kind: "host", name: host, facts: facts}
    services.each do |service|
      key = "#{id}/#{service}"
      items[key] = {id: key, parent: id, kind: "service", name: service, facts: facts.merge(service: service)}
    end
  end
  send_answer(put: items.values)
  send_answer("complete")
end

def add_host(inventory, values)
  raise "Set plugins.ssh-fleet.inventory first" unless inventory
  env, host = values.values_at("environment", "host")
  host_name(host)
  raise "Invalid environment" unless /\A[\w.-]+\z/.match?(env)
  File.open(inventory, File::RDWR | File::CREAT | File::APPEND, 0600) do |file|
    raise "Inventory is busy" unless file.flock(File::LOCK_EX)
    contents = file.read
    raise "Host already in inventory" if contents.lines.any? { |line| line.sub(/#.*/, "").split[1] == host }
    file.write((contents.empty? || contents.end_with?("\n") ? "" : "\n") + "#{env} #{host}\n")
  end
  send_answer(finished: {say: "Added #{host}", select: "ssh:#{host}", changed: [inventory]})
end

def run(action, host, values)
  case action
  when "copy"
    send_answer(finished: {then: {copy: host}})
  when "ssh", "tunnel"
    args = []
    if action == "tunnel"
      local, remote = %w[local remote].map do |name|
        port = Integer(values.fetch(name), 10)
        raise "Port out of range" unless (1..65535).cover?(port)
        port
      end
      args = ["-N", "-o", "ExitOnForwardFailure=yes", "-L", "127.0.0.1:#{local}:localhost:#{remote}"]
    end
    send_answer(finished: {then: {terminal: {program: "ssh", args: args + ["--", host]}}})
  else raise "Unknown action"
  end
end

begin
  request = JSON.parse(STDIN.readline)
  raise "Expected protocol 1" unless request["protocol"] == 1
  settings = request["settings"] || {}
  inventory = settings["inventory"].to_s.strip
  inventory = inventory.empty? ? nil : File.expand_path(inventory)
  item = request["item"] || {}
  values = request["values"] || {}
  case request.fetch("ask")
  when "scan"
    scan(inventory)
  when "preview"
    host = host_name(item.dig("facts", "host"))
    service = item.dig("facts", "service")
    command = "uptime"
    if service
      raise "Invalid service" unless /\A[\w.-]+\z/.match?(service)
      command = "systemctl is-active -- #{service}"
    end
    out, err, status = Open3.capture3("ssh", "-oBatchMode=yes", "-oConnectTimeout=5",
                                     "-oStrictHostKeyChecking=yes", "--", host, command)
    raise (err.strip.empty? ? "SSH failed (#{status})" : err.strip) unless status.success? || (service && status.exitstatus == 3)
    send_answer(doc: {blocks: [{block: "title", text: host}, {block: "note", text: out.strip}]})
  when "run"
    if request["action"] == "add"
      add_host(inventory, values)
    else
      run(request["action"], host_name(item.dig("facts", "host")), values)
    end
  when "suggest"
    send_answer(suggestions: [])
  else raise "Unknown request"
  end
rescue StandardError => error
  send_answer(failed: {title: "SSH Fleet could not finish", cause: error.message})
end
