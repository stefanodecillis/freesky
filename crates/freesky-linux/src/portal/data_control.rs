//! The clipboard where the compositor lets a program without a window use it (KWin).

use std::sync::Arc;

use super::clipboard::Clipboard;

pub fn connect() -> Option<Arc<dyn Clipboard>> {
    standard::connect().or_else(wlroots::connect)
}

/// The same protocol exists twice, under the name wlroots gave it and as the standard
/// that followed. Only the type names differ.
macro_rules! data_control {
    ($name:ident, $($path:ident)::+, $device:ident $Device:ident, $manager:ident $Manager:ident,
     $offer:ident $Offer:ident, $source:ident $Source:ident) => {
        mod $name {
            use std::{
                collections::HashMap,
                os::fd::{AsFd, OwnedFd},
                sync::{
                    Arc, Mutex,
                    atomic::{AtomicBool, Ordering},
                },
                time::Duration,
            };

            use async_trait::async_trait;
            use wayland_client::{
                Connection, Dispatch, EventQueue, Proxy, QueueHandle,
                backend::ObjectId,
                delegate_noop, event_created_child,
                globals::{GlobalListContents, registry_queue_init},
                protocol::{
                    wl_registry::{self, WlRegistry},
                    wl_seat::WlSeat,
                },
            };
            use $($path)::+::{
                $device::{self, $Device},
                $manager::$Manager,
                $offer::{self, $Offer},
                $source::{self, $Source},
            };

            use crate::{
                error::{Result, lost},
                portal::clipboard::{Clipboard, Contents, Reads, read_pipe, text_contents, worth_saving},
            };

            /// Tells our own offers from other people's when they come back to us.
            const OURS: &str = "application/x-freesky";

            type Current = Option<($Offer, Vec<String>)>;

            #[derive(Default)]
            struct Shared {
                current: Mutex<Current>,
                reads: Reads,
                closing: AtomicBool,
            }

            struct DataControl {
                conn: Connection,
                qh: QueueHandle<State>,
                manager: $Manager,
                device: $Device,
                shared: Arc<Shared>,
                saved: Mutex<Option<Contents>>,
                /// What we gave back last, for as long as it is still there.
                returned: Mutex<Contents>,
            }

            pub fn connect() -> Option<Arc<dyn Clipboard>> {
                let conn = Connection::connect_to_env().ok()?;
                let (globals, mut queue) = registry_queue_init::<State>(&conn).ok()?;
                let qh = queue.handle();
                let manager: $Manager = globals.bind(&qh, 1..=1, ()).ok()?;
                let seat: WlSeat = globals.bind(&qh, 1..=1, ()).ok()?;
                let device = manager.get_data_device(&seat, &qh, ());
                let shared = Arc::new(Shared::default());
                let mut state = State { shared: shared.clone(), offers: HashMap::new() };
                queue.roundtrip(&mut state).ok()?;
                std::thread::Builder::new().name("freesky-clipboard".into()).spawn(move || receive(queue, state)).ok()?;
                let (saved, returned) = Default::default();
                Some(Arc::new(DataControl { conn, qh, manager, device, shared, saved, returned }))
            }

            fn receive(mut queue: EventQueue<State>, mut state: State) {
                while !state.shared.closing.load(Ordering::SeqCst) && queue.blocking_dispatch(&mut state).is_ok() {}
            }

            impl DataControl {
                fn serve(&self, contents: Contents) -> Result<()> {
                    if contents.is_empty() {
                        self.device.set_selection(None);
                    } else {
                        let kinds: Vec<String> = contents.iter().map(|(kind, _)| kind.clone()).collect();
                        let source = self.manager.create_data_source(&self.qh, contents);
                        kinds.into_iter().chain([OURS.to_owned()]).for_each(|kind| source.offer(kind));
                        self.device.set_selection(Some(&source));
                    }
                    self.conn.flush().map_err(|_| lost("the compositor closed the connection"))
                }

                async fn read_current(&self) -> Contents {
                    let current = self.shared.current.lock().unwrap().clone();
                    let Some((offer, kinds)) = current else { return Contents::new() };
                    if kinds.iter().any(|kind| kind == OURS) {
                        return self.returned.lock().unwrap().clone();
                    }
                    let mut contents = Contents::new();
                    for kind in worth_saving(&kinds) {
                        let Ok((reader, writer)) = std::io::pipe() else { continue };
                        offer.receive(kind.clone(), writer.as_fd());
                        let sent = self.conn.flush().is_ok();
                        // The other side has its own copy, and ours would keep the pipe open.
                        drop(writer);
                        let read = tokio::task::spawn_blocking(move || read_pipe(OwnedFd::from(reader)));
                        if sent && let Ok(Some(data)) = read.await {
                            contents.push((kind.clone(), data));
                        }
                    }
                    contents
                }
            }

            #[async_trait]
            impl Clipboard for DataControl {
                async fn offer(&self, text: &str) -> Result<()> {
                    if self.saved.lock().unwrap().is_none() {
                        let contents = self.read_current().await;
                        *self.saved.lock().unwrap() = Some(contents);
                    }
                    let before = self.shared.reads.count();
                    self.serve(text_contents(text))?;
                    // Klipper is told not to read it. Others get a moment to.
                    self.shared.reads.settle(before, Duration::from_millis(30)).await;
                    Ok(())
                }

                async fn taken(&self, wait: Duration) -> bool {
                    self.shared.reads.wait(wait).await
                }

                async fn restore(&self) {
                    let saved = self.saved.lock().unwrap().take();
                    if let Some(saved) = saved {
                        *self.returned.lock().unwrap() = saved.clone();
                        let _ = self.serve(saved);
                    }
                }
            }

            impl Drop for DataControl {
                fn drop(&mut self) {
                    self.shared.closing.store(true, Ordering::SeqCst);
                    // Destroying the device ends our ownership and wakes nothing, a sync does.
                    self.device.destroy();
                    self.conn.display().sync(&self.qh, ());
                    let _ = self.conn.flush();
                }
            }

            struct State {
                shared: Arc<Shared>,
                offers: HashMap<ObjectId, Vec<String>>,
            }

            impl Dispatch<$Device, ()> for State {
                fn event(
                    state: &mut Self,
                    _: &$Device,
                    event: $device::Event,
                    (): &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    match event {
                        $device::Event::DataOffer { id } => {
                            state.offers.insert(id.id(), Vec::new());
                        }
                        $device::Event::Selection { id } => {
                            let kinds = id.as_ref().and_then(|offer| state.offers.remove(&offer.id()));
                            let new = id.map(|offer| (offer, kinds.unwrap_or_default()));
                            let old = std::mem::replace(&mut *state.shared.current.lock().unwrap(), new);
                            if let Some((offer, _)) = old {
                                offer.destroy();
                            }
                        }
                        $device::Event::PrimarySelection { id: Some(offer) } => {
                            state.offers.remove(&offer.id());
                            offer.destroy();
                        }
                        _ => {}
                    }
                }

                event_created_child!(State, $Device, [
                    $device::EVT_DATA_OFFER_OPCODE => ($Offer, ()),
                ]);
            }

            impl Dispatch<$Offer, ()> for State {
                fn event(
                    state: &mut Self,
                    offer: &$Offer,
                    event: $offer::Event,
                    (): &(),
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    if let $offer::Event::Offer { mime_type } = event
                        && let Some(kinds) = state.offers.get_mut(&offer.id())
                    {
                        kinds.push(mime_type);
                    }
                }
            }

            impl Dispatch<$Source, Contents> for State {
                fn event(
                    state: &mut Self,
                    source: &$Source,
                    event: $source::Event,
                    contents: &Contents,
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                    match event {
                        $source::Event::Send { mime_type, fd } => {
                            let data = contents.iter().find(|(kind, _)| *kind == mime_type).map(|(_, data)| data.clone());
                            let shared = state.shared.clone();
                            // A reader that is slow must not hold up everything else.
                            std::thread::spawn(move || {
                                if let Some(data) = data {
                                    let _ = std::io::Write::write_all(&mut std::fs::File::from(fd), &data);
                                }
                                shared.reads.add(&mime_type);
                            });
                        }
                        $source::Event::Cancelled => source.destroy(),
                        _ => {}
                    }
                }
            }

            impl Dispatch<WlRegistry, GlobalListContents> for State {
                fn event(
                    _: &mut Self,
                    _: &WlRegistry,
                    _: wl_registry::Event,
                    _: &GlobalListContents,
                    _: &Connection,
                    _: &QueueHandle<Self>,
                ) {
                }
            }

            delegate_noop!(State: ignore $Manager);
            delegate_noop!(State: ignore WlSeat);
            delegate_noop!(State: ignore wayland_client::protocol::wl_callback::WlCallback);
        }
    };
}

data_control!(
    standard, wayland_protocols::ext::data_control::v1::client,
    ext_data_control_device_v1 ExtDataControlDeviceV1,
    ext_data_control_manager_v1 ExtDataControlManagerV1,
    ext_data_control_offer_v1 ExtDataControlOfferV1,
    ext_data_control_source_v1 ExtDataControlSourceV1
);

data_control!(
    wlroots, wayland_protocols_wlr::data_control::v1::client,
    zwlr_data_control_device_v1 ZwlrDataControlDeviceV1,
    zwlr_data_control_manager_v1 ZwlrDataControlManagerV1,
    zwlr_data_control_offer_v1 ZwlrDataControlOfferV1,
    zwlr_data_control_source_v1 ZwlrDataControlSourceV1
);
