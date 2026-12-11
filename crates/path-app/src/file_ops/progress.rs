use std::sync::{Arc, Mutex};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, S_OK},
        UI::Shell::{
            COPYENGINE_E_CANCELLED, COPYENGINE_E_USER_CANCELLED, COPYENGINE_S_USER_IGNORED,
            COPYENGINE_S_YES, IFileOperationProgressSink, IFileOperationProgressSink_Impl,
            IShellItem,
        },
    },
    core::{HRESULT, PCWSTR, Ref, Result, implement},
};

#[derive(Default)]
pub(super) struct Progress {
    completed: bool,
    skipped: bool,
    cancelled: bool,
    failure: Option<HRESULT>,
}

impl Progress {
    fn error(&mut self, result: HRESULT) {
        match result {
            COPYENGINE_E_CANCELLED | COPYENGINE_E_USER_CANCELLED => self.cancelled = true,
            code if code == HRESULT::from_win32(ERROR_CANCELLED.0) => self.cancelled = true,
            code if code.is_err() => {
                self.failure.get_or_insert(code);
            }
            _ => {}
        }
    }

    fn item(&mut self, result: HRESULT) {
        match result {
            S_OK | COPYENGINE_S_YES => self.completed = true,
            COPYENGINE_S_USER_IGNORED => self.skipped = true,
            _ => self.error(result),
        }
    }

    pub(super) fn status(&mut self, performed: Result<()>, aborted: Result<bool>) -> String {
        if let Err(error) = performed {
            self.error(error.code());
        }
        let aborted = aborted.unwrap_or_else(|error| {
            self.error(error.code());
            true
        });
        if let Some(code) = self.failure {
            let prefix = if self.completed {
                "Часть действий выполнена. Ошибка"
            } else {
                "Операция не выполнена"
            };
            return format!("{prefix} ({})", windows::core::Error::from(code).message());
        }
        if self.cancelled || (aborted && !self.skipped) {
            return if self.completed {
                "Операция прервана. Часть действий выполнена".into()
            } else {
                "Операция прервана".into()
            };
        }
        if self.skipped {
            return if self.completed {
                "Часть элементов пропущена".into()
            } else {
                "Элементы пропущены".into()
            };
        }
        "Операция завершена".into()
    }
}

#[implement(IFileOperationProgressSink)]
pub(super) struct ProgressSink(pub Arc<Mutex<Progress>>);

impl IFileOperationProgressSink_Impl for ProgressSink_Impl {
    fn StartOperations(&self) -> Result<()> {
        Ok(())
    }

    fn FinishOperations(&self, result: HRESULT) -> Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .error(result);
        Ok(())
    }

    fn PreCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .item(result);
        Ok(())
    }

    fn PreMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
    ) -> Result<()> {
        Ok(())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        result: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .item(result);
        Ok(())
    }

    fn PreDeleteItem(&self, _: u32, _: Ref<IShellItem>) -> Result<()> {
        Ok(())
    }

    fn PostDeleteItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        result: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .item(result);
        Ok(())
    }

    fn PreRenameItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostRenameItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<IShellItem>, _: &PCWSTR) -> Result<()> {
        Ok(())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<IShellItem>,
    ) -> Result<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> Result<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> Result<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> Result<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> Result<()> {
        Ok(())
    }
}
