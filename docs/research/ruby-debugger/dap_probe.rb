# A plain DAP client driving `rdbg` + a Rails server, to check what Lenz's client will need.
# Usage: ruby dap_probe.rb APP_DIR OUT_DIR [server|puma-workers]
require 'socket'
require 'json'
require 'net/http'
require 'fileutils'

APP, OUT, MODE = ARGV[0], ARGV[1], (ARGV[2] || 'server')
FileUtils.mkdir_p OUT
SOCK = File.join(OUT, "dap-#{MODE}.sock")
PORT = MODE == 'server' ? 3911 : 3912
CTRL = File.join(APP, 'app/controllers/posts_controller.rb')
File.delete(SOCK) if File.exist?(SOCK)

T0 = Process.clock_gettime(Process::CLOCK_MONOTONIC)
def now = ((Process.clock_gettime(Process::CLOCK_MONOTONIC) - T0) * 1000).round(1)
LOG = File.open(File.join(OUT, "messages-#{MODE}.jsonl"), 'w')
$results = []
def note(name, ok, detail = nil)
  $results << { check: name, ok: ok, at_ms: now, detail: detail }
  puts format('%-8s %-48s %s', ok ? 'PASS' : 'FAIL', name, detail.to_s[0, 160])
end

cmd = MODE == 'server' ?
  %W[bundle exec rdbg --open --sock-path=#{SOCK} -c -- bin/rails server -p #{PORT}] :
  %W[bundle exec rdbg --open --sock-path=#{SOCK} -c -- puma -w 2 -p #{PORT}]
env = { 'DISABLE_SPRING' => '1', 'RUBY_DEBUG_LOG_LEVEL' => 'INFO' }
out = File.open(File.join(OUT, "debuggee-#{MODE}.log"), 'w')
pid = Process.spawn(env, *cmd, chdir: APP, out: out, err: out, pgroup: true)

# 1. The socket appears once rdbg is listening (before the app boots: rdbg waits for a client).
sleep 0.02 until File.socket?(SOCK) || now > 30_000
note 'socket listening', File.socket?(SOCK), "#{now} ms after spawn"
sock = UNIXSocket.new(SOCK)

$seq = 0
$stray = []
$pending = {}
$events = Queue.new
$lock = Mutex.new
Thread.new do
  loop do
    header = sock.gets or break
    unless header.start_with?('Content-Length:')
      $stray << header
      next
    end
    len = header[/Content-Length: (\d+)/, 1].to_i
    sock.read(2)
    msg = JSON.parse(sock.read(len))
    LOG.puts({ t: now, dir: '<', msg: msg }.to_json)
    if msg['type'] == 'response'
      q = $lock.synchronize { $pending.delete(msg['request_seq']) }
      q&.push(msg)
    else
      $events.push(msg)
    end
  end
rescue IOError, Errno::ECONNRESET
end

def request(sock, command, args = {}, timeout: 30)
  q = Queue.new
  seq = $lock.synchronize { $seq += 1; $pending[$seq] = q; $seq }
  body = { seq: seq, type: 'request', command: command, arguments: args }.to_json
  LOG.puts({ t: now, dir: '>', msg: JSON.parse(body) }.to_json)
  t = now
  sock.write("Content-Length: #{body.bytesize}\r\n\r\n#{body}")
  r = q.pop(timeout: timeout)
  [r, (now - t).round(1)]
end

$seen = []
def wait_event(name, timeout: 60)
  deadline = now + timeout * 1000
  loop do
    if (i = $seen.index { |e| e['event'] == name && (!block_given? || yield(e)) })
      return $seen.delete_at(i)
    end
    rest = (deadline - now) / 1000.0
    return nil if rest <= 0
    e = $events.pop(timeout: rest) or return nil
    $seen << e
  end
end

def http(path, timeout: 120)
  Thread.new do
    t = now
    begin
      res = Net::HTTP.start('127.0.0.1', PORT, read_timeout: timeout) { |h| h.get(path) }
      [res.code, (now - t).round(1)]
    rescue => e
      [e.class.name, (now - t).round(1)]
    end
  end
end

r, ms = request(sock, 'initialize', { clientID: 'lenz', adapterID: 'rdbg', linesStartAt1: true, columnsStartAt1: true,
                                     pathFormat: 'path', supportsVariableType: true })
note 'initialize', r&.dig('success'), "#{ms} ms; #{r&.dig('body')&.keys&.size} capabilities"
note 'initialized event', !wait_event('initialized', timeout: 10).nil?
r, ms = request(sock, 'launch', {})
note 'launch (nonstop)', r&.dig('success'), "#{ms} ms"

r, ms = request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [{ line: 7 }] })
note 'setBreakpoints line 7 (pending: file not loaded yet)', r&.dig('success') && r.dig('body', 'breakpoints', 0, 'verified') == false, "#{ms} ms #{r&.dig('body', 'breakpoints')}"
r, ms = request(sock, 'setExceptionBreakpoints', { filters: [] })
note 'setExceptionBreakpoints []', r&.dig('success'), "#{ms} ms"
r, ms = request(sock, 'configurationDone')
note 'configurationDone', r&.dig('success'), "#{ms} ms"

# 2. Rails boots; poll until it answers on a path without the breakpoint.
boot_from = now
ready = false
until ready || now - boot_from > 90_000
  begin
    Net::HTTP.start('127.0.0.1', PORT, open_timeout: 1, read_timeout: 5) { |h| h.get('/up') }
    ready = true
  rescue Errno::ECONNREFUSED, Net::OpenTimeout
    sleep 0.05
  end
end
note 'rails answering under rdbg', ready, "#{(now - boot_from).round} ms after configurationDone (first /up includes first-request load)"

# 3. A request hits the line breakpoint.
t = now
req = http('/posts')
stop = wait_event('stopped', timeout: 60)
note 'stopped at breakpoint', stop&.dig('body', 'reason') == 'breakpoint', "#{(now - t).round(1)} ms after GET; #{stop&.dig('body')}"
tid = stop&.dig('body', 'threadId')
changed = wait_event('breakpoint', timeout: 0.01) { |e| e.dig('body', 'breakpoint', 'verified') }
note 'pending breakpoint verified once loaded (event)', !changed.nil?, changed&.dig('body').to_s

r, ms = request(sock, 'threads')
note 'threads', r&.dig('success'), "#{ms} ms; #{r&.dig('body', 'threads')&.size} threads: #{r&.dig('body', 'threads')&.map { _1['name'] }&.first(4)}"

r, ms = request(sock, 'stackTrace', { threadId: tid, startFrame: 0, levels: 20 })
frames = r&.dig('body', 'stackFrames') || []
top = frames.first || {}
note 'stackTrace (20 levels)', top.dig('source', 'path') == CTRL && top['line'] == 7,
     "#{ms} ms; totalFrames=#{r&.dig('body', 'totalFrames')}; top=#{top['name']} #{top.dig('source', 'path')&.sub(APP, '')}:#{top['line']}"
app_frames = frames.count { |f| f.dig('source', 'path').to_s.start_with?(APP) }
note 'frames inside app vs library', true, "#{app_frames} of #{frames.size} returned frames are in the app"
r2, ms2 = request(sock, 'stackTrace', { threadId: tid, startFrame: 20, levels: 200 })
note 'stackTrace remainder (delayed loading)', r2&.dig('success'), "#{ms2} ms; #{r2&.dig('body', 'stackFrames')&.size} more frames"

r, ms = request(sock, 'scopes', { frameId: top['id'] })
scopes = r&.dig('body', 'scopes') || []
note 'scopes', r&.dig('success'), "#{ms} ms; #{scopes.map { "#{_1['name']}(#{_1['variablesReference']})" }}"
locals = scopes.find { _1['name'] =~ /local/i } || scopes.first || {}
r, ms = request(sock, 'variables', { variablesReference: locals['variablesReference'] })
vars = r&.dig('body', 'variables') || []
note 'variables (locals)', vars.any? { _1['name'] == 'count' }, "#{ms} ms; #{vars.map { "#{_1['name']}=#{_1['value'][0, 30]}:#{_1['type']}(#{_1['variablesReference']})" }.first(8)}"
selfv = vars.find { _1['name'] == 'self' } || vars.find { _1['variablesReference'].to_i > 0 }
if selfv
  r, ms = request(sock, 'variables', { variablesReference: selfv['variablesReference'] })
  kids = r&.dig('body', 'variables') || []
  note 'expand child object', r&.dig('success'), "#{ms} ms; #{selfv['name']} -> #{kids.size} children: #{kids.map { _1['name'] }.first(6)}"
end

[['count + 1', 'watch'], ['Post.first.title', 'repl'], ['greeting', 'hover'], ['params.to_unsafe_h', 'repl'],
 ['no_such_name', 'repl']].each do |expr, ctx|
  r, ms = request(sock, 'evaluate', { expression: expr, frameId: top['id'], context: ctx })
  note "evaluate #{ctx}: #{expr}", expr == 'no_such_name' ? !r&.dig('success') || r.dig('body', 'result').to_s =~ /NameError/ : r&.dig('success'),
       "#{ms} ms; #{(r&.dig('body', 'result') || r&.dig('message')).to_s[0, 80]}"
end
r, ms = request(sock, 'evaluate', { expression: 'count = 42', frameId: top['id'], context: 'repl' })
r, _ = request(sock, 'evaluate', { expression: 'count', frameId: top['id'], context: 'watch' })
note 'set value through evaluate', r&.dig('body', 'result') == '42', "#{ms} ms; count now #{r&.dig('body', 'result')}"
r, ms = request(sock, 'evaluate', { expression: ',info', frameId: top['id'], context: 'repl' })
note 'debugger command in repl (,info)', r&.dig('success'), "#{ms} ms; #{r&.dig('body', 'result').to_s[0, 60].inspect}"
r, ms = request(sock, 'completions', { text: 'Post.fir', column: 9, frameId: top['id'] })
note 'completions', r&.dig('success'), "#{ms} ms; #{r&.dig('body', 'targets')&.map { _1['label'] }&.first(5)}"

# 4. Stepping.
$seen.clear
r, ms = request(sock, 'next', { threadId: tid })
s = wait_event('stopped', timeout: 30)
r3, _ = request(sock, 'stackTrace', { threadId: tid, startFrame: 0, levels: 1 })
note 'next (step over)', r3&.dig('body', 'stackFrames', 0, 'line') == 8, "#{ms} ms ack; stopped=#{s&.dig('body', 'reason')} line=#{r3&.dig('body', 'stackFrames', 0, 'line')}"
request(sock, 'next', { threadId: tid }); wait_event('stopped', timeout: 30)
request(sock, 'next', { threadId: tid }); wait_event('stopped', timeout: 30)
r, ms = request(sock, 'stepIn', { threadId: tid })
s = wait_event('stopped', timeout: 30)
r3, _ = request(sock, 'stackTrace', { threadId: tid, startFrame: 0, levels: 1 })
f = r3&.dig('body', 'stackFrames', 0) || {}
note 'stepIn', s&.dig('body', 'reason') == 'step', "#{ms} ms; now in #{f['name']} #{f.dig('source', 'path').to_s.split('/').last(2).join('/')}:#{f['line']}"
r, ms = request(sock, 'stepOut', { threadId: tid })
s = wait_event('stopped', timeout: 30)
r3, _ = request(sock, 'stackTrace', { threadId: tid, startFrame: 0, levels: 1 })
f = r3&.dig('body', 'stackFrames', 0) || {}
note 'stepOut', s&.dig('body', 'reason') == 'step', "#{ms} ms; now in #{f['name']} #{f.dig('source', 'path').to_s.split('/').last(2).join('/')}:#{f['line']}"

# 5. Continue: the request completes.
request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [] })
r, ms = request(sock, 'continue', { threadId: tid })
code, total = req.value
note 'continue -> response', code == '200', "#{ms} ms ack; HTTP #{code} after #{total} ms incl. time stopped"

# 6. Conditional breakpoint that never holds, and a logpoint.
r, ms = request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [{ line: 7, condition: 'count > 100' }, { line: 10, logMessage: 'LOGPOINT count={count}' }] })
note 'conditional + logpoint set', r&.dig('success'), "#{ms} ms #{r&.dig('body', 'breakpoints')&.map { _1['verified'] }}"
$seen.clear
code, total = http('/posts').value
out_ev = wait_event('output', timeout: 5) { |e| e.dig('body', 'output').to_s.include?('LOGPOINT') }
note 'false condition does not stop', code == '200' && $seen.none? { _1['event'] == 'stopped' }, "HTTP #{code} in #{total} ms"
note 'logpoint output event', !out_ev.nil?, out_ev&.dig('body', 'output').to_s.strip
request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [] })

# 7. Exception breakpoint.
r, ms = request(sock, 'setExceptionBreakpoints', { filters: ['RuntimeError'] })
note 'exception filter RuntimeError', r&.dig('success'), "#{ms} ms"
$seen.clear
req = http('/posts?boom=1')
s = wait_event('stopped', timeout: 30)
note 'stopped on exception', s&.dig('body', 'reason') == 'exception', s&.dig('body').to_s
if s
  r, ms = request(sock, 'exceptionInfo', { threadId: s.dig('body', 'threadId') })
  note 'exceptionInfo', r&.dig('success'), "#{ms} ms; #{r&.dig('body')&.slice('exceptionId', 'description')}"
  request(sock, 'setExceptionBreakpoints', { filters: [] })
  request(sock, 'continue', { threadId: s.dig('body', 'threadId') })
end
code, _ = req.value
note 'exception request completes (500 expected)', code == '500', "HTTP #{code}"

# 8. binding.break in the source stops the debugger too.
$seen.clear
req = http('/posts?bb=1')
s = wait_event('stopped', timeout: 30)
note 'binding.break stops', !s.nil?, s&.dig('body').to_s
request(sock, 'continue', { threadId: s.dig('body', 'threadId') }) if s
code, _ = req.value
note 'binding.break request completes', code == '200', "HTTP #{code}"

# 9. Edit the file (Zeitwerk reloads it in development); the client re-sends the moved breakpoint.
original = File.read(CTRL)
File.write(CTRL, original.sub("  def index\n", "  def index\n    # added line 1\n    # added line 2\n"))
r, ms = request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [{ line: 9 }] })
note 'breakpoint re-sent at moved line 9', r&.dig('success'), "#{ms} ms #{r&.dig('body', 'breakpoints')}"
$seen.clear
req = http('/posts')
s = wait_event('stopped', timeout: 30)
if s
  r3, _ = request(sock, 'stackTrace', { threadId: s.dig('body', 'threadId'), startFrame: 0, levels: 1 })
  note 'stops at moved line after reload', r3&.dig('body', 'stackFrames', 0, 'line') == 9, "line #{r3&.dig('body', 'stackFrames', 0, 'line')}"
  request(sock, 'setBreakpoints', { source: { path: CTRL }, breakpoints: [] })
  request(sock, 'continue', { threadId: s.dig('body', 'threadId') })
else
  note 'stops at moved line after reload', false, 'no stop'
end
req.value
File.write(CTRL, original)

# 10. Pause while idle.
$seen.clear
r, ms = request(sock, 'pause', { threadId: 1 })
s = wait_event('stopped', timeout: 10)
note 'pause while idle', !s.nil?, "#{ms} ms ack; #{s&.dig('body')}"
if s
  r, _ = request(sock, 'threads')
  note 'threads while paused', true, r&.dig('body', 'threads')&.map { _1['name'] }&.first(6).to_s
  request(sock, 'continue', { threadId: s.dig('body', 'threadId') })
end

# 11. Terminate the debuggee.
t = now
r, ms = request(sock, 'disconnect', { terminateDebuggee: true }, timeout: 15)
note 'disconnect terminateDebuggee', r&.dig('success'), "#{ms} ms"
exited = nil
200.times { exited = Process.waitpid(pid, Process::WNOHANG) and break; sleep 0.05 }
note 'process exits after disconnect', !exited.nil?, "#{(now - t).round} ms"
unless exited
  Process.kill('TERM', -pid) rescue nil
  sleep 2
  Process.kill('KILL', -pid) rescue nil
  Process.wait(pid) rescue nil
end
File.write(File.join(OUT, "results-#{MODE}.json"), JSON.pretty_generate($results))
puts "#{$results.count { _1[:ok] }}/#{$results.size} passed; stray lines before DAP: #{$stray.size}"
