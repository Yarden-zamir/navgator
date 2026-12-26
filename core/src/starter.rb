require "json"
request = JSON.parse(STDIN.readline)
case request.fetch("ask")
when "scan"
  puts JSON.generate(put: [{id: "PLUGIN_ID:acorn", kind: "project", name: "Acorn"}])
  puts JSON.generate("complete")
else
  puts JSON.generate(failed: {title: "Unsupported request"})
end
