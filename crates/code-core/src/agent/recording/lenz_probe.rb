# Lenz's Recording probe helper for Ruby. A Recording's driver requires it (its path is in LENZ_PROBE_HELPER) and
# runs the call it observes in `LenzProbe.record { ... }`. While the block runs, a TracePoint writes each watched
# step's value as one JSON line to the file in LENZ_PROBE_FILE. A value is read just after its line ran, when the
# frame moves past it or returns; a parameter on a `def` or block line is read as the method or block is called.
# The steps come from the JSON file in LENZ_PROBE_STEPS: [{"file": absolute path, "line": from 1, "name": "count"}].
# A name is a local, an @ivar, an @@cvar, a $global or a constant; other names are skipped. Lenz removes this file
# with the rest of the Recording's private folder.
require "json"

module LenzProbe
  NAME = /\A(?:[a-z_][A-Za-z0-9_]*|@{1,2}[A-Za-z_][A-Za-z0-9_]*|\$[A-Za-z_][A-Za-z0-9_]*|[A-Z][A-Za-z0-9_]*)\z/
  MAX_HITS = 5_000
  MAX_TEXT = 500

  # By file (as given and as its real path, so a symlinked folder matches), then by line: the names to read.
  @steps = {}
  JSON.parse(File.read(ENV.fetch("LENZ_PROBE_STEPS"))).each do |s|
    next unless s["name"].is_a?(String) && NAME.match?(s["name"]) && s["line"].is_a?(Integer)
    path = File.expand_path(s["file"].to_s)
    real = begin
      File.realpath(path)
    rescue StandardError
      path
    end
    [path, real].uniq.each { |p| ((@steps[p] ||= {})[s["line"]] ||= []) << s["name"] }
  end
  @paths = {}
  @out = File.open(ENV.fetch("LENZ_PROBE_FILE"), "a")
  @out.sync = true
  @hits = Hash.new(0)
  @written = 0

  class << self
    # The watched lines of the file Ruby names `path`, or nil.
    def lines(path)
      @paths.fetch(path) { @paths[path] = @steps[path] || @steps[File.expand_path(path)] }
    end

    # Whether the frame has `name`, and its value.
    def read(binding, name)
      receiver = binding.receiver
      case name
      when /\A@@/
        klass = receiver.is_a?(Module) ? receiver : receiver.class
        klass.class_variable_defined?(name) ? [true, klass.class_variable_get(name)] : [false, nil]
      when /\A@/ then receiver.instance_variable_defined?(name) ? [true, receiver.instance_variable_get(name)] : [false, nil]
      when /\A\$/ then global_variables.include?(name.to_sym) ? [true, binding.eval(name)] : [false, nil]
      when /\A[A-Z]/
        owner = receiver.is_a?(Module) ? receiver : receiver.class
        owner.const_defined?(name) ? [true, owner.const_get(name)] : [false, nil]
      else binding.local_variable_defined?(name) ? [true, binding.local_variable_get(name)] : [false, nil]
      end
    rescue StandardError
      [false, nil]
    end

    # A value as Ruby inspects it, cut to MAX_TEXT characters.
    def text(value)
      shown = value.inspect.to_s
      shown.length > MAX_TEXT ? "#{shown[0, MAX_TEXT]}…" : shown
    rescue StandardError => e
      "#<#{e.class} in inspect>"
    end

    def write(file, line, names, binding)
      names.each do |name|
        found, value = read(binding, name)
        next unless found
        key = [file, line, name]
        @hits[key] += 1
        next if (@written += 1) > MAX_HITS
        @out.puts(JSON.generate({ "anchor" => "#{file}:#{line}", "name" => name, "value" => text(value), "hit" => @hits[key] }))
      end
    end

    # Runs the block with the probes on and returns what it returns.
    def record
      # A line waiting to be read, by frame depth: it is read once that frame or a shallower one moves on.
      pending = {}
      trace = TracePoint.new(:line, :call, :b_call, :return, :b_return) do |tp|
        watched = lines(tp.path)
        next unless watched
        if tp.event == :call || tp.event == :b_call
          names = watched[tp.lineno]
          write(tp.path, tp.lineno, names, tp.binding) if names
          next
        end
        depth = caller_locations.size
        pending.keys.each { |d| write(*pending.delete(d)) if d >= depth }
        next unless tp.event == :line
        names = watched[tp.lineno]
        pending[depth] = [tp.path, tp.lineno, names, tp.binding] if names
      end
      trace.enable { yield }
    ensure
      pending&.each_value { |was| write(*was) }
      @out.flush
    end
  end
end
