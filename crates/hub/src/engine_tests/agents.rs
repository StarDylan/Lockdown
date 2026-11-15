//! Desktop computers (Phase 3): a "desktop" rule reaches every computer of
//! the person's that's online, and acks from it count for its person.

use super::*;
use crate::time::MINUTE;
use lockdown_protocol::{AgentPresence, AlarmState, HubMessage, Level};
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
    /// Links and connects a computer for `person`.
    async fn computer(&self, person: &str, name: &str) -> Computer {
        let (id, _) = db::create_device(&self.engine.db, person, name, Some("macos"), START)
            .await
            .unwrap();
        let row = db::device(&self.engine.db, &id).await.unwrap().unwrap();
        let (tx, rx) = unbounded_channel();
        let conn = self.engine.agents.connect(&row.id, tx);
        self.engine
            .agent_presence(&row.id, conn, Some(AgentPresence { in_use: true }))
            .await
            .unwrap();
        Computer { row, conn, rx }
    }
}

const PRINTER: &[(&str, &str)] = &[("alertname", "PrinterPaper"), ("severity", "p-low")];

#[tokio::test]
async fn a_desktop_rule_reaches_the_persons_computers() {
    let w = world().await;
    let mut mac = w.computer("dylan", "Dylan's Mac").await;
    let mut pc = w.computer("sam", "Sam's PC").await;
    w.rules("dylan", &[(Level::Low, 0, "desktop")]).await;
    w.rules("sam", &[(Level::Low, 10, "desktop")]).await;
    let id = w.fire(PRINTER).await;
    assert_eq!(mac.alerts(), [id]);
    assert!(pc.alerts().is_empty(), "Sam's rule waits 10 minutes");
    assert!(w.ha.take().is_empty(), "nobody's phone buzzes");
    let d = db::deliveries(&w.engine.db, id).await.unwrap();
    assert!(d
        .iter()
        .any(|d| d.channel == "desktop" && d.device_id.as_deref() == Some("dylans_mac")));
    w.advance(10 * MINUTE).await;
    assert_eq!(pc.alerts(), [id]);
}

#[tokio::test]
async fn a_desktop_rule_with_no_computer_online_is_recorded() {
    let w = world().await;
    let mac = w.computer("dylan", "Dylan's Mac").await;
    w.engine
        .agent_presence(&mac.row.id, mac.conn, None)
        .await
        .unwrap();
    w.rules("dylan", &[(Level::Low, 0, "desktop")]).await;
    let id = w.fire(PRINTER).await;
    let d = db::deliveries(&w.engine.db, id).await.unwrap();
    let mine: Vec<_> = d.iter().filter(|d| d.person_id == "dylan").collect();
    assert_eq!(mine.len(), 1);
    assert_eq!(mine[0].outcome, "failed");
    assert_eq!(mine[0].error.as_deref(), Some("no computer online"));
}

#[tokio::test]
async fn an_ack_on_the_computer_counts_for_its_person() {
    let w = world().await;
    let mac = w.computer("dylan", "Dylan's Mac").await;
    let id = w.fire(PRINTER).await;
    w.engine.agent_ack(&mac.row, id).await.unwrap();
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
