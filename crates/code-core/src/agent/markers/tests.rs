use lenz_agent::tools::Request;

use super::*;
use crate::agent::tests::{ask, project};

const CONTROLLER: &str = "\
class OrdersController < ApplicationController
  # params[:qty] arrives as a string
  def create
    qty = params[:qty].to_i
    region = ENV.fetch('REGION', 'eu')
    ActiveSupport::Notifications.instrument('order.paid', qty: qty)
  end
end
";
const LISTENER: &str = "ActiveSupport::Notifications.subscribe('order.paid') do |event|\n  ship(event)\nend\n";
const SCRIPT: &str = "#!/usr/bin/env bash\nqty=$1\n";

fn shown(found: &[Location]) -> Vec<(String, u32, String)> {
    found.iter().map(|l| (l.file.clone(), l.line, l.note.clone().unwrap_or_default())).collect()
}

#[test]
fn sources_mark_where_values_enter_and_filter_by_path_and_name() {
    let (_d, ws) = project(&[("app/orders_controller.rb", CONTROLLER), ("config/listener.rb", LISTENER), ("bin/ship", SCRIPT),
        ("notes.txt", "params[:qty]\n"), ("main.go", "os.Getenv(\"X\")\n")]);
    let Answer::Sources { found, scanned } = ask(&ws, Request::Sources { path: None, name: None }).unwrap() else { panic!() };
    assert_eq!(shown(&found), [
        ("app/orders_controller.rb".into(), 4, "request: a request parameter (Rails)".into()),
        ("app/orders_controller.rb".into(), 5, "environment: an environment variable".into()),
        ("bin/ship".into(), 2, "parameter: a script or function argument".into()),
    ], "the comment, the text file and Go are not read; the script is Bash by its first line");
    assert_eq!(found[0].text, "qty = params[:qty].to_i");
    assert_eq!((scanned.files, scanned.skipped), (3, 0));

    let Answer::Sources { found, .. } = ask(&ws, Request::Sources { path: Some("app".into()), name: Some("region".into()) }).unwrap() else { panic!() };
    assert_eq!(shown(&found), [("app/orders_controller.rb".into(), 5, "environment: an environment variable".into())]);
    let Answer::Sources { found, .. } = ask(&ws, Request::Sources { path: Some("app".into()), name: Some("reg".into()) }).unwrap() else { panic!() };
    assert!(found.is_empty(), "names match whole words");
    assert!(ask(&ws, Request::Sources { path: Some("../".into()), name: None }).is_err());
}

#[test]
fn links_follow_a_key_or_the_keys_on_a_line_across_files() {
    let (_d, ws) = project(&[("app/orders_controller.rb", CONTROLLER), ("config/listener.rb", LISTENER)]);
    let by_key = ask(&ws, Request::Links(LinkKey::Key("order.paid".into()))).unwrap();
    let by_line = ask(&ws, Request::Links(LinkKey::Line { file: "app/orders_controller.rb".into(), line: 6 })).unwrap();
    assert_eq!(by_key, by_line);
    let Answer::Links { links, scanned } = by_key else { panic!() };
    assert_eq!(links.len(), 1);
    let link = &links[0];
    assert_eq!((link.key.as_str(), link.kind.as_str(), link.evidence.as_str()), ("order.paid", "event", "same event name"));
    assert_eq!(link.emits.iter().map(|l| (l.file.as_str(), l.line)).collect::<Vec<_>>(), [("app/orders_controller.rb", 6)]);
    assert_eq!(link.receives.iter().map(|l| (l.file.as_str(), l.line)).collect::<Vec<_>>(), [("config/listener.rb", 1)]);
    assert_eq!(scanned.files, 2);

    let none = ask(&ws, Request::Links(LinkKey::Line { file: "app/orders_controller.rb".into(), line: 4 })).unwrap_err();
    assert_eq!(none, "Lenz's link rules find no key on app/orders_controller.rb:4; read the line and give the key instead");
    assert!(ask(&ws, Request::Links(LinkKey::Line { file: "app/orders_controller.rb".into(), line: 99 })).unwrap_err().contains("no line 99"));
    let Answer::Links { links, .. } = ask(&ws, Request::Links(LinkKey::Key("order.refunded".into()))).unwrap() else { panic!() };
    assert!(links.is_empty());
}

#[test]
fn a_cancelled_scan_stops() {
    let (_d, ws) = project(&[("app/orders_controller.rb", CONTROLLER)]);
    let cancel = Cancel::default();
    cancel.cancel();
    assert_eq!(ws.sources(None, None, &cancel).unwrap_err(), cancelled());
}
