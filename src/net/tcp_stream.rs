use crate::{event::Event, session::Session};
use libmudtelnet::bytes::Bytes;
use log::{debug, error};
use std::{
    net::TcpStream,
    sync::mpsc::{Receiver, Sender},
    thread,
};

use super::event_loop::{NetworkEventLoop, WakingSender};
use super::tls::create_tls_connection;

pub const BUFFER_SIZE: usize = 32 * 1024;

pub fn spawn_connect_thread(
    mut session: Session,
    world_name: String,
    connection: super::MudConnection,
) -> thread::JoinHandle<()> {
    thread::Builder::new()
        .name("connect-thread".to_string())
        .spawn(move || session.connect(&world_name, connection))
        .unwrap()
}

/// Spawn a single network thread using mio-based event loop.
/// This replaces the separate receive and transmit threads to fix TLS race conditions.
///
/// Takes a sender for outgoing data and a channel to send back the WakingSender.
/// The WakingSender wraps the original sender with a waker that immediately wakes
/// the event loop when data is sent, eliminating the worst-case 10ms poll timeout delay.
pub fn spawn_network_thread(
    world_name: String,
    id: u64,
    session: Session,
    stream: TcpStream,
    tls: bool,
    host: &str,
    tls_validation: super::tls::CertificateValidation,
    transmit_sender: Sender<Option<Bytes>>,
    transmit_receiver: Receiver<Option<Bytes>>,
    waking_sender_tx: Sender<WakingSender>,
) -> thread::JoinHandle<()> {
    let host = host.to_string();
    thread::Builder::new()
        .name("network-event-loop".to_string())
        .spawn(move || {
            debug!("Network event loop thread starting (tls: {})", tls);

            let mut event_loop = if tls {
                // Create TLS connection
                let tls_conn = match create_tls_connection(&host, tls_validation) {
                    Ok(conn) => conn,
                    Err(e) => {
                        error!("Failed to create TLS connection: {}", e);
                        let _ = session.main_writer.send(Event::Network(
                            world_name.clone(),
                            id,
                            Box::new(Event::RetryBlocked(e.to_string())),
                        ));
                        let _ = session.main_writer.send(Event::WorldInfo(
                            world_name.clone(),
                            id,
                            format!("TLS initialization failed: {}", e),
                        ));
                        let _ = session
                            .main_writer
                            .send(Event::Disconnected(world_name.clone(), id));
                        return;
                    }
                };

                match NetworkEventLoop::new_tls(
                    world_name.clone(),
                    stream,
                    tls_conn,
                    transmit_receiver,
                    session.clone(),
                ) {
                    Ok((el, waker)) => {
                        // Send the WakingSender back to the main thread
                        let _ = waking_sender_tx.send(WakingSender::new(transmit_sender, waker));
                        el
                    }
                    Err(e) => {
                        error!("Failed to create TLS event loop: {}", e);
                        let _ = session.main_writer.send(Event::Network(
                            world_name.clone(),
                            id,
                            Box::new(Event::RetryBlocked(e.to_string())),
                        ));
                        let _ = session.main_writer.send(Event::WorldInfo(
                            world_name.clone(),
                            id,
                            format!("Event loop creation failed: {}", e),
                        ));
                        let _ = session
                            .main_writer
                            .send(Event::Disconnected(world_name.clone(), id));
                        return;
                    }
                }
            } else {
                match NetworkEventLoop::new_plain(
                    world_name.clone(),
                    stream,
                    transmit_receiver,
                    session.clone(),
                ) {
                    Ok((el, waker)) => {
                        // Send the WakingSender back to the main thread
                        let _ = waking_sender_tx.send(WakingSender::new(transmit_sender, waker));
                        el
                    }
                    Err(e) => {
                        error!("Failed to create event loop: {}", e);
                        let _ = session.main_writer.send(Event::Network(
                            world_name.clone(),
                            id,
                            Box::new(Event::RetryBlocked(e.to_string())),
                        ));
                        let _ = session.main_writer.send(Event::WorldInfo(
                            world_name.clone(),
                            id,
                            format!("Event loop creation failed: {}", e),
                        ));
                        let _ = session
                            .main_writer
                            .send(Event::Disconnected(world_name.clone(), id));
                        return;
                    }
                }
            };

            event_loop.run();
            if let Some(error) = event_loop.fatal_error.take() {
                let _ = session.main_writer.send(Event::Network(
                    world_name.clone(),
                    id,
                    Box::new(Event::RetryBlocked(error)),
                ));
            }
            let _ = session
                .main_writer
                .send(Event::Disconnected(world_name, id));
            debug!("Network event loop thread exiting");
        })
        .unwrap()
}
