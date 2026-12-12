use super::{login_user_info, EventSender};
use jlivertool_core::bilibili::api::{BiliApi, QrCodeStatus, UserInfoData};
use jlivertool_core::events::Event;
use jlivertool_core::types::Cookies;
use std::time::Duration;
use tokio::task::JoinHandle;
use tracing::{error, warn};

pub(super) struct Account {
    pub cookies: Cookies,
    pub user_info: Option<UserInfoData>,
}

#[derive(Default)]
pub(super) struct QrLogin {
    pending: Option<(u64, JoinHandle<Option<Account>>)>,
}

impl QrLogin {
    pub fn start(&mut self, request_id: u64, api: BiliApi, events: EventSender) {
        self.abort();
        let task = tokio::spawn(async move {
            let result = poll(request_id, api, &events).await;
            let status = match &result {
                Ok(_) => QrCodeStatus::Success,
                Err(status) => *status,
            };
            let _ = events.send(Event::QrLoginStatus { request_id, status });
            result.ok()
        });
        self.pending = Some((request_id, task));
    }

    pub fn abort(&mut self) {
        if let Some((_, task)) = self.pending.take() {
            task.abort();
        }
    }

    pub fn cancel(&mut self, request_id: u64) {
        if matches!(self.pending, Some((id, _)) if id == request_id) {
            self.abort();
        }
    }

    // The UI acknowledges Success only if it hasn't already cancelled or started
    // another login. Until then even a completed task owns its cookies privately.
    pub async fn confirm(&mut self, request_id: u64) -> Option<Account> {
        let (_, task) = self.pending.take_if(|(id, _)| *id == request_id)?;
        task.await.ok().flatten()
    }
}

async fn poll(
    request_id: u64,
    api: BiliApi,
    events: &EventSender,
) -> Result<Account, QrCodeStatus> {
    let qr = api.qr_generate().await.map_err(|e| {
        error!("Failed to generate QR code: {}", e);
        QrCodeStatus::Error
    })?;
    let _ = events.send(Event::QrCodeGenerated {
        request_id,
        url: qr.url,
    });

    const INTERVAL: Duration = Duration::from_secs(2);
    for _ in 0..60 {
        tokio::time::sleep(INTERVAL).await;
        let (status, cookies) = match api.qr_poll(&qr.qrcode_key).await {
            Ok(result) => result,
            Err(e) => {
                error!("Failed to poll QR status: {}", e);
                tokio::time::sleep(INTERVAL).await;
                continue;
            }
        };
        match status {
            QrCodeStatus::NeedScan | QrCodeStatus::NeedConfirm => {
                let _ = events.send(Event::QrLoginStatus { request_id, status });
            }
            QrCodeStatus::Expired | QrCodeStatus::Error => return Err(status),
            QrCodeStatus::Success => {
                let mut cookies = cookies.ok_or(QrCodeStatus::Error)?;
                cookies.ensure_buvid3();
                let user_info = match api.with_cookies(cookies.clone()).nav().await {
                    Ok(nav) if nav.is_login => Some(login_user_info(nav)),
                    Ok(_) => None,
                    Err(e) => {
                        warn!("Failed to get user info: {}", e);
                        None
                    }
                };
                return Ok(Account { cookies, user_info });
            }
        }
    }
    Err(QrCodeStatus::Expired)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn cancel_stops_the_matching_task_only() {
        let (mut tx, rx) = tokio::sync::oneshot::channel::<()>();
        let task = tokio::spawn(async move {
            let _ = rx.await;
            None
        });
        let mut login = QrLogin {
            pending: Some((2, task)),
        };
        login.cancel(1);
        assert!(login.confirm(1).await.is_none());
        assert!(!tx.is_closed());
        login.cancel(2);
        tokio::time::timeout(Duration::from_secs(1), tx.closed())
            .await
            .expect("cancellation must drop the polling future");
        assert!(login.confirm(2).await.is_none());
    }

    #[tokio::test]
    async fn completed_credentials_are_discarded_on_cancel_and_can_only_be_accepted_once() {
        let success = || {
            tokio::spawn(async {
                Some(Account {
                    cookies: Cookies::default(),
                    user_info: None,
                })
            })
        };
        let task = success();
        while !task.is_finished() {
            tokio::task::yield_now().await;
        }
        let mut login = QrLogin {
            pending: Some((1, task)),
        };
        login.cancel(1);
        assert!(login.confirm(1).await.is_none());

        login.pending = Some((2, success()));
        assert!(login.confirm(1).await.is_none());
        assert!(login.confirm(2).await.is_some());
        assert!(login.confirm(2).await.is_none());
    }
}
