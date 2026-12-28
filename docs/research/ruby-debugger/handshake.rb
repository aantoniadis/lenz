# Handshake-only trials: does connecting as soon as the socket file appears race rdbg's startup?
# Usage: ruby handshake.rb APP_DIR OUT_DIR MODE(immediate|wait-line) TRIALS
require 'socket'
require 'json'
require 'fileutils'

APP, OUT, MODE, TRIALS = ARGV[0], ARGV[1], ARGV[2], ARGV[3].to_i
FileUtils.mkdir_p OUT
def mono = Process.clock_gettime(Process::CLOCK_MONOTONIC)
ok = 0
TRIALS.times do |i|
  sock_path = File.join(OUT, "hs-#{MODE}-#{i}.sock")
  log = File.join(OUT, "hs-#{MODE}-#{i}.log")
  File.delete(sock_path) if File.exist?(sock_path)
  r, w = IO.pipe
  t0 = mono
  pid = Process.spawn({ 'DISABLE_SPRING' => '1' },
                      *%W[bundle exec rdbg --open --sock-path=#{sock_path} -c -- bin/rails server -p #{3930 + i}],
                      chdir: APP, out: w, err: w, pgroup: true)
  w.close
  lines = []
  reader = Thread.new { r.each_line { |l| lines << l } rescue nil }
  if MODE == 'wait-line'
    sleep 0.01 until lines.any? { _1.include?('wait for debugger connection') } || mono - t0 > 20
  else
    sleep 0.01 until File.socket?(sock_path) || mono - t0 > 20
  end
  connect_at = ((mono - t0) * 1000).round
  answer = nil
  begin
    s = UNIXSocket.new(sock_path)
    body = { seq: 1, type: 'request', command: 'initialize', arguments: { clientID: 'lenz', adapterID: 'rdbg' } }.to_json
    s.write("Content-Length: #{body.bytesize}\r\n\r\n#{body}")
    junk = []
    while IO.select([s], nil, nil, 5)
      hdr = s.gets or break
      if hdr.start_with?("Content-Length")
        answer = true
        break
      end
      junk << hdr
    end
    answer ||= "nothing usable"
    $junk_total = ($junk_total || 0) + (junk.empty? ? 0 : 1)
    puts "   skipped #{junk.size} stray lines: #{junk.join.inspect[0, 160]}" unless junk.empty?
  rescue => e
    answer = "#{e.class}"
  end
  ok += 1 if answer == true
  puts format('trial %2d %-9s connect at %5d ms -> %s', i, MODE, connect_at, answer == true ? 'answered' : "NO ANSWER (#{answer.inspect})")
  Process.kill('TERM', -pid) rescue nil
  sleep 0.5
  Process.kill('KILL', -pid) rescue nil
  Process.wait(pid) rescue nil
  reader.join(1)
  File.write(log, lines.join)
end
puts "#{MODE}: #{ok}/#{TRIALS} answered; #{$junk_total || 0} had stray lines first"
