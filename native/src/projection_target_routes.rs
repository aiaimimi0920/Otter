//! Offline catalog entries bind their peer/remote device; retain only validated advertisements without connection/send permissions.
use super::{envelope, name_valid, Error};
use serde::Deserialize;
use sha2::{Digest, Sha256};
#[derive(Debug)]
pub enum Route {
    SharedLoom,
    OfflinePeer {
        peer_id: String,
        peer_name: String,
        remote_device_id: String,
        advertised_available: bool,
    },
}
impl Route {
    pub(crate) fn available(&self) -> bool {
        matches!(
            self,
            Self::SharedLoom
                | Self::OfflinePeer {
                    advertised_available: true,
                    ..
                }
        )
    }
    pub(crate) fn offline_id(peer: &str, device: &str) -> Option<String> {
        (peer.strip_prefix("loom-").is_some_and(envelope::digest)
            && envelope::identifier(device)
            && !device.starts_with("peer-target:"))
        .then(|| {
            format!(
                "peer-target:{:x}",
                Sha256::digest(format!("{peer}\n{device}"))
            )
        })
    }
}
pub(super) enum Wire {
    SharedLoom {
        has_peer_id: bool,
    },
    OfflinePeer {
        peer_id: String,
        peer_name: String,
        remote_device_id: String,
        delivery_available: bool,
        transfer_protocol: Option<String>,
        unavailable_reason: Option<String>,
    },
}
impl<'de> Deserialize<'de> for Wire {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::{Error as _, IgnoredAny};
        use std::borrow::Cow;
        fn present<'de, D: serde::Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
            IgnoredAny::deserialize(d).map(|_| true)
        }
        struct RouteTag<'a> {
            route: Cow<'a, str>,
            peer_id: bool,
        }
        otter_core::impl_json_object! {
            for RouteTag<'a> (allow_unknown) {
                req "route" => route: Cow<'a, str> [seed otter_core::json_obj::BorrowCow::new()],
                def "peerId" => peer_id: bool [with present],
            }
        }
        struct OfflinePeerRaw {
            peer_id: String,
            peer_name: String,
            remote_device_id: String,
            delivery_available: bool,
            transfer_protocol: Option<String>,
            unavailable_reason: Option<String>,
        }
        otter_core::impl_json_object! {
            for OfflinePeerRaw (allow_unknown) {
                req "peerId" => peer_id: String,
                req "peerName" => peer_name: String,
                req "remoteDeviceId" => remote_device_id: String,
                req "deliveryAvailable" => delivery_available: bool,
                def "transferProtocol" => transfer_protocol: Option<String>,
                def "unavailableReason" => unavailable_reason: Option<String>,
            }
        }
        let raw = <&'de serde_json::value::RawValue>::deserialize(deserializer)?;
        let s = raw.get();
        let tag = serde_json::from_str::<RouteTag<'_>>(s).map_err(D::Error::custom)?;
        match tag.route.as_ref() {
            "shared_loom" => Ok(Self::SharedLoom {
                has_peer_id: tag.peer_id,
            }),
            "offline_peer" => serde_json::from_str::<OfflinePeerRaw>(s)
                .map(|v| Self::OfflinePeer {
                    peer_id: v.peer_id,
                    peer_name: v.peer_name,
                    remote_device_id: v.remote_device_id,
                    delivery_available: v.delivery_available,
                    transfer_protocol: v.transfer_protocol,
                    unavailable_reason: v.unavailable_reason,
                })
                .map_err(D::Error::custom),
            other => Err(D::Error::unknown_variant(
                other,
                &["shared_loom", "offline_peer"],
            )),
        }
    }
}
impl Wire {
    pub(super) fn validate(self, id: &str) -> Result<Route, Error> {
        match self {
            Self::SharedLoom { has_peer_id } => {
                if id.starts_with("peer-target:") || has_peer_id {
                    return Err(Error::Entry);
                }
                Ok(Route::SharedLoom)
            }
            Self::OfflinePeer {
                peer_id,
                peer_name,
                remote_device_id,
                delivery_available,
                transfer_protocol,
                unavailable_reason,
            } => {
                if Route::offline_id(&peer_id, &remote_device_id).as_deref() != Some(id)
                    || !name_valid(&peer_name, 128, false)
                    || (delivery_available
                        && transfer_protocol.as_deref() != Some("loom.offline-transfer.v1"))
                    || (!delivery_available
                        && unavailable_reason.as_deref()
                            != Some("offline_peer_delivery_not_implemented"))
                {
                    return Err(Error::Entry);
                }
                Ok(Route::OfflinePeer {
                    peer_id,
                    peer_name,
                    remote_device_id,
                    advertised_available: delivery_available,
                })
            }
        }
    }
}
