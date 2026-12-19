use std::sync::Mutex;

use super::*;
use crate::result::lineage;
use crate::run::tests::{GOOD, Reader, files, task};

fn message(id: u64, method: &str, params: Value) -> String { json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string() }

fn result(handled: &Handled) -> Value {
    let response: Value = serde_json::from_str(handled.response.as_deref().expect("a response")).unwrap();
    response
}

#[test]
fn an_agent_asked_one_question_is_offered_only_its_submit_tool() {
    let files = files();
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    let listed = result(&handle(&message(1, "tools/list", json!({})), Some((&mut toolbox, &Cancel::default())), true));
    let names: Vec<&str> = listed["result"]["tools"].as_array().unwrap().iter().filter_map(|t| t["name"].as_str()).collect();
    assert_eq!((names.len(), names.iter().filter(|n| n.starts_with("submit_")).copied().collect::<Vec<_>>()), (20, vec!["submit_sketch"]));
}

#[test]
fn lenz_answers_the_handshake_lists_its_tools_and_runs_calls_through_the_toolbox() {
    let files = files();
    let mut toolbox = Toolbox::new(task(), &Reader, &files, &lineage::NoEvidence);
    let cancel = Cancel::default();
    let mut send = |line: &str, asked: bool| handle(line, asked.then_some((&mut toolbox, &cancel)), false);

    let init = result(&send(&message(1, "initialize", json!({ "protocolVersion": "2025-06-18", "capabilities": {} })), true));
    assert_eq!(init["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(init["result"]["serverInfo"]["name"], "lenz");
    let newest = result(&send(&message(2, "initialize", json!({ "protocolVersion": "2099-01-01" })), true));
    assert_eq!(newest["result"]["protocolVersion"], VERSIONS[0]);
    // Notifications and responses get no reply.
    assert!(send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, true).response.is_none());
    assert!(send(r#"{"jsonrpc":"2.0","id":9,"result":{}}"#, true).response.is_none());

    let listed = result(&send(&message(3, "tools/list", json!({})), true));
    let tools = listed["result"]["tools"].as_array().unwrap();
    assert_eq!(tools.len(), 25, "every reading tool, the proposing one, the drawing one and every submit tool, whatever is asked");
    assert_eq!(tools.iter().find(|t| t["name"] == "draw_canvas").expect("the drawing tool")["annotations"]["readOnlyHint"], true, "a drawing changes no file");
    let submit = tools.iter().find(|t| t["name"] == "submit_sketch").expect("the task's submit tool");
    assert_eq!(submit["annotations"]["readOnlyHint"], true);
    assert_eq!(tools.iter().filter(|t| t["annotations"]["readOnlyHint"] == false).map(|t| &t["name"]).collect::<Vec<_>>(), ["propose_change"]);
    assert_eq!(submit["inputSchema"]["type"], "object");

    // Lenz refuses calls while no question is asked, and answers the rest.
    assert_eq!(result(&send(&message(30, "ping", json!({})), false))["result"], json!({}));
    let early = send(&message(4, "tools/call", json!({ "name": "read", "arguments": { "file": "shop/shipping.py", "start": 1, "end": 1 } })), false);
    assert_eq!(result(&early)["result"]["isError"], true);
    let read = send(&message(5, "tools/call", json!({ "name": "read", "arguments": { "file": "shop/shipping.py", "start": 1, "end": 1 } })), true);
    let reply = result(&read);
    assert_eq!(reply["id"], 5);
    assert_eq!(reply["result"]["isError"], false);
    assert!(reply["result"]["content"][0]["text"].as_str().unwrap().contains("def cost"));
    assert_eq!(read.call.as_ref().map(|c| c.name.as_str()), Some("read"));

    let submitted = send(&message(6, "tools/call", json!({ "name": "submit_sketch", "arguments": serde_json::from_str::<Value>(GOOD).unwrap() })), true);
    assert!(submitted.call.unwrap().reply.submitted.is_some());

    assert_eq!(result(&send(&message(7, "resources/list", json!({})), true))["error"]["code"], -32601);
    assert_eq!(result(&send("{oops", true))["error"]["code"], -32700);
    assert_eq!(result(&send("[]", true))["error"]["code"], -32600);
    assert_eq!(result(&send(&message(8, "tools/call", json!({})), true))["error"]["code"], -32602);
}

/// A writer the relay's output goes to, readable by the test.
#[derive(Clone, Default)]
struct Shared(Arc<Mutex<Vec<u8>>>);
impl Write for Shared {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> { self.0.lock().unwrap().extend_from_slice(buf); Ok(buf.len()) }
    fn flush(&mut self) -> io::Result<()> { Ok(()) }
}

#[test]
fn the_relay_reaches_lenz_with_the_token_and_strangers_do_not() {
    let mut bridge = Bridge::open().unwrap();
    let file = bridge.file().to_owned();
    let text = std::fs::read_to_string(&file).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::metadata(file.parent().unwrap()).unwrap().permissions().mode() & 0o777, 0o700);
    }
    let (events, inbox) = mpsc::channel::<Inbound>();
    bridge.serve(events, |inbound| inbound).unwrap();

    // A stranger with the address but not the token gets nowhere.
    let address = text.lines().next().unwrap();
    let mut stranger = TcpStream::connect(address).unwrap();
    writeln!(stranger, "not-the-token\n{}", message(1, "ping", json!({}))).unwrap();

    let output = Shared::default();
    let request = format!("{}\n", message(2, "ping", json!({})));
    let (relay_file, relay_output) = (file.clone(), output.clone());
    let relay = thread::spawn(move || relay_with(&relay_file, io::Cursor::new(request), relay_output));

    let wait = Duration::from_secs(5);
    let Ok(Inbound::Connected(id, mut writer)) = inbox.recv_timeout(wait) else { panic!("the relay did not connect") };
    // Once the agent is connected nothing else may be, and its token goes; the open connection still works.
    bridge.shut();
    assert!(!file.exists() && !file.parent().unwrap().exists());
    let Ok(Inbound::Line(from, line)) = inbox.recv_timeout(wait) else { panic!("no message") };
    assert_eq!((from, line), (id, message(2, "ping", json!({}))));
    // The relay's input ended: Lenz sees the connection close only after it can still reply.
    writeln!(writer, r#"{{"jsonrpc":"2.0","id":2,"result":{{}}}}"#).unwrap();
    assert!(matches!(inbox.recv_timeout(wait), Ok(Inbound::Gone(gone)) if gone == id));
    writer.shutdown(std::net::Shutdown::Both).unwrap();
    relay.join().unwrap().unwrap();
    assert_eq!(String::from_utf8(output.0.lock().unwrap().clone()).unwrap(), "{\"jsonrpc\":\"2.0\",\"id\":2,\"result\":{}}\n");
    assert!(inbox.recv_timeout(Duration::from_millis(200)).is_err(), "the stranger never got through");

    drop(bridge);
    assert!(!file.exists() && !file.parent().unwrap().exists(), "the run removes its token");
    assert!(relay_with(&file, io::empty(), io::sink()).is_err());
}
