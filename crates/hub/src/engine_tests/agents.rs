//! Desktop computers (Phase 3): alerts reach a connected computer, acks
//! from it count for its person, and a computer going away reroutes once
//! the change has settled.

use super::*;
use crate::engine::SETTLE;
use lockdown_protocol::{AgentPresence, AlarmState, HubMessage};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver};

struct Computer {
    row: db::DeviceRow,
    conn: u64,
    rx: UnboundedReceiver<HubMessage>,
}

impl Computer {
    fn alerts(&mut self) -> Vec<i64> {
        let mut out = vec![];
        while let Ok(m) = self.rx.try_recv() {
            if let HubMessage::Alert { alarm } = m {
                out.push(alarm.id);
            }
        }
        out
    }
}

impl World {
    /// Links and connects a computer for `person`, in use, and lets that settle.
    async fn computer(&self, person: &str, name: &str) -> Computer {
        let (id, _) = db::create_device(&self.engine.db, person, name, Some("macos"), START)
            .await
            .unwrap();
        let row = db::device(&self.engine.db, &id).await.unwrap().unwrap();
        let c = self.connect(row).await;
        self.advance(SETTLE + MINUTE).await;
        c
    }

    async fn connect(&self, row: db::DeviceRow) -> Computer {
        let (tx, rx) = unbounded_channel();
        let conn = self.engine.agents.connect(&row.id, tx);
        self.engine
            .agent_presence(&row.id, conn, Some(AgentPresence { in_use: true }))
            .await
            .unwrap();
        Computer { row, conn, rx }
    }

    async fn disconnect(&self, c: &Computer) {
        self.engine
            .agent_presence(&c.row.id, c.conn, None)
            .await
            .unwrap();
    }
}

const PRINTER: &[(&str, &str)] = &[
    ("alertname", "PrinterPaper"),
    ("severity", "notice"),
    ("route", "desk-first"),
];

#[tokio::test]
async fn an_alert_reaches_the_computer_in_use_instead_of_phones() {
    let w = world().await;
    let mut mac = w.computer("dylan", "Dylan's Mac").await;
    w.ha.take();
    let id = w.fire(PRINTER).await;
    assert_eq!(mac.alerts(), [id]);
    assert!(w.ha.take().is_empty(), "nobody's phone buzzes");
    let d = db::deliveries(&w.engine.db, id).await.unwrap();
    assert!(d
        .iter()
        .any(|d| d.channel == "desktop" && d.device_id.as_deref() == Some("dylans_mac")));
}

#[tokio::test]
async fn an_ack_on_the_computer_counts_for_its_person() {
    let w = world().await;
    let mac = w.computer("dylan", "Dylan's Mac").await;
    let id = w.fire(PRINTER).await;
    w.engine
        .agent_ack(&mac.row, id, Some("Loaded paper".into()))
        .await
        .unwrap();
    assert_eq!(w.alarm(id).await.state(), AlarmState::Acknowledged);
    let ev = db::alarm_events(&w.engine.db, id).await.unwrap();
    let ack = ev.iter().find(|e| e.action == "ack").unwrap();
    assert_eq!(ack.device_id.as_deref(), Some("dylans_mac"));
    let list = w.engine.agent_alarms("dylan").await.unwrap();
    assert!(list
        .iter()
        .any(|a| a.id == id && a.acked_by_me && a.my_ack_at.is_some()));
    // Sam's computer would show it too (D25), not acked by Sam.
    let sams = w.engine.agent_alarms("sam").await.unwrap();
    assert!(sams.iter().any(|a| a.id == id && !a.acked_by_me));
}

#[tokio::test]
async fn a_computer_going_away_reroutes_to_phones_after_the_settle() {
    let w = world().await;
    let mac = w.computer("dylan", "Dylan's Mac").await;
    let id = w.fire(PRINTER).await;
    w.ha.take();
    w.disconnect(&mac).await;
    w.advance(MINUTE).await;
    assert!(w.ha.take().is_empty(), "not before the settle time");
    w.advance(SETTLE).await;
    // Nobody at a computer: the chain's next target, phones at home.
    assert_eq!(who(&w.ha.take()), ["dylan", "sam"]);
    assert!(w.events(id).await.contains(&"rerouted".to_string()));
}

#[tokio::test]
async fn a_computer_that_drops_and_comes_back_doesnt_reroute() {
    let w = world().await;
    let mac = w.computer("dylan", "Dylan's Mac").await;
    w.fire(PRINTER).await;
    w.ha.take();
    w.disconnect(&mac).await;
    w.advance(30 * crate::time::SECOND).await;
    let _back = w.connect(mac.row.clone()).await;
    w.advance(SETTLE + MINUTE).await;
    assert!(w.ha.take().is_empty());
}
