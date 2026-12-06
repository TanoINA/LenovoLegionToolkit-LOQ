use std::collections::BTreeMap;
use std::ffi::c_void;

use windows::Win32::Foundation::RPC_E_CHANGED_MODE;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
    CoInitializeSecurity, CoSetProxyBlanket, CoUninitialize, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_AUTHN_LEVEL_DEFAULT, RPC_C_IMP_LEVEL_IMPERSONATE, SAFEARRAY,
};
use windows::Win32::System::Ole::{
    SafeArrayAccessData, SafeArrayCreateVector, SafeArrayDestroy, SafeArrayGetLBound,
    SafeArrayGetUBound, SafeArrayUnaccessData,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VT_ARRAY, VT_BOOL, VT_BSTR, VT_EMPTY, VT_I1, VT_I2, VT_I4, VT_I8, VT_NULL,
    VT_UI1, VT_UI2, VT_UI4, VT_UI8, VariantClear,
};
use windows::Win32::System::Wmi::{
    IWbemClassObject, IWbemLocator, IWbemServices, WBEM_FLAG_FORWARD_ONLY,
    WBEM_FLAG_NONSYSTEM_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE, WbemLocator,
};
use windows::core::{BSTR, PCWSTR};

use crate::HwError;

pub const NS_WMI: &str = r"root\WMI";
pub const NS_CIMV2: &str = r"root\CIMV2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WmiValue {
    Null,
    Bool(bool),
    U8(u8),
    I32(i32),
    U32(u32),
    I64(i64),
    U64(u64),
    String(String),
    Bytes(Vec<u8>),
    U16Array(Vec<u16>),
    I32Array(Vec<i32>),
    U32Array(Vec<u32>),
}

impl WmiValue {
    pub fn as_i32(&self) -> Option<i32> {
        match *self {
            Self::U8(v) => Some(i32::from(v)),
            Self::I32(v) => Some(v),
            Self::U32(v) => i32::try_from(v).ok(),
            Self::I64(v) => i32::try_from(v).ok(),
            Self::U64(v) => i32::try_from(v).ok(),
            Self::Bool(b) => Some(i32::from(b)),
            _ => None,
        }
    }

    pub fn as_u32(&self) -> Option<u32> {
        match *self {
            Self::U8(v) => Some(u32::from(v)),
            Self::U32(v) => Some(v),
            Self::I32(v) => Some(v as u32),
            Self::U64(v) => u32::try_from(v).ok(),
            Self::I64(v) => u32::try_from(v).ok(),
            Self::Bool(b) => Some(u32::from(b)),
            _ => None,
        }
    }

    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Self::U8(v) => Some(u64::from(v)),
            Self::U64(v) => Some(v),
            Self::U32(v) => Some(u64::from(v)),
            Self::I32(v) => u64::try_from(v).ok(),
            Self::I64(v) => u64::try_from(v).ok(),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match *self {
            Self::Bool(b) => Some(b),
            Self::U8(v) => Some(v != 0),
            Self::I32(v) => Some(v != 0),
            Self::U32(v) => Some(v != 0),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::String(s) => Some(s.as_str()),
            _ => None,
        }
    }

    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            Self::Bytes(b) => Some(b.as_slice()),
            _ => None,
        }
    }

    /// Converts WMI COM numeric arrays (Windows maps MOF `uint16[]` to `VT_ARRAY | VT_I4`) to `Vec<u16>`.
    pub fn as_u16_vec(&self) -> Option<Vec<u16>> {
        match self {
            Self::U16Array(v) => Some(v.clone()),
            Self::I32Array(v) => Some(v.iter().map(|&x| x as u16).collect()),
            Self::U32Array(v) => Some(v.iter().map(|&x| x as u16).collect()),
            Self::Bytes(v) => Some(v.iter().map(|&x| u16::from(x)).collect()),
            _ => None,
        }
    }

    /// Converts WMI COM numeric arrays (Windows maps MOF `uint32[]` to `VT_ARRAY | VT_I4`) to `Vec<u32>`.
    pub fn as_u32_vec(&self) -> Option<Vec<u32>> {
        match self {
            Self::U32Array(v) => Some(v.clone()),
            Self::I32Array(v) => Some(v.iter().map(|&x| x as u32).collect()),
            Self::U16Array(v) => Some(v.iter().map(|&x| u32::from(x)).collect()),
            Self::Bytes(v) => Some(v.iter().map(|&x| u32::from(x)).collect()),
            _ => None,
        }
    }
}

pub type WmiRow = BTreeMap<String, WmiValue>;

struct ComGuard {
    should_uninit: bool,
}

impl ComGuard {
    fn init() -> Result<Self, HwError> {
        // SAFETY: Initializes COM apartment for the calling thread; tolerates already-initialized STA/MTA.
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_ok() {
            // Best-effort process COM security init; ignore RPC_E_TOO_LATE when already configured.
            let _ = unsafe {
                CoInitializeSecurity(
                    None,
                    -1,
                    None,
                    None,
                    RPC_C_AUTHN_LEVEL_DEFAULT,
                    RPC_C_IMP_LEVEL_IMPERSONATE,
                    None,
                    EOAC_NONE,
                    None,
                )
            };
            Ok(Self {
                should_uninit: true,
            })
        } else if hr == RPC_E_CHANGED_MODE {
            Ok(Self {
                should_uninit: false,
            })
        } else {
            Err(HwError::Wmi {
                op: "CoInitializeEx",
                message: hr.message(),
            })
        }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninit {
            // SAFETY: Balances a successful `CoInitializeEx` on this thread.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

fn connect_namespace(namespace: &str) -> Result<IWbemServices, HwError> {
    // SAFETY: Creates in-proc WbemLocator COM object after `ComGuard::init()`.
    let locator: IWbemLocator = unsafe {
        CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)
    }
    .map_err(|e| HwError::Wmi {
        op: "CoCreateInstance(WbemLocator)",
        message: e.to_string(),
    })?;

    let ns = BSTR::from(namespace);
    // SAFETY: Connects to local WMI namespace with default credentials.
    let services = unsafe {
        locator.ConnectServer(
            &ns,
            &BSTR::new(),
            &BSTR::new(),
            &BSTR::new(),
            0,
            &BSTR::new(),
            None,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "ConnectServer",
        message: format!("{namespace}: {e}"),
    })?;

    // SAFETY: Sets impersonation blanket required by Lenovo WMI providers.
    unsafe {
        CoSetProxyBlanket(
            &services,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "CoSetProxyBlanket",
        message: e.to_string(),
    })?;

    Ok(services)
}

pub fn exists(namespace: &str, wql: &str) -> bool {
    let Ok(_com) = ComGuard::init() else {
        return false;
    };
    {
        let Ok(services) = connect_namespace(namespace) else {
            return false;
        };
        let lang = BSTR::from("WQL");
        let query_bstr = BSTR::from(wql);

        // SAFETY: Executes forward-only WQL query; all COM pointers drop before `_com`.
        let Ok(enumerator) = (unsafe {
            services.ExecQuery(
                &lang,
                &query_bstr,
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )
        }) else {
            return false;
        };

        let _ = unsafe {
            CoSetProxyBlanket(
                &enumerator,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
        };
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        // SAFETY: Reads at most one instance; `objs`, `enumerator`, and `services` all drop
        // at the end of this inner block, strictly BEFORE `_com` calls `CoUninitialize()`.
        let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned) };
        hr.is_ok() && returned > 0 && objs[0].is_some()
    }
}

pub fn query(namespace: &str, wql: &str) -> Result<Vec<WmiRow>, HwError> {
    let _com = ComGuard::init()?;
    let services = connect_namespace(namespace)?;
    let lang = BSTR::from("WQL");
    let query_bstr = BSTR::from(wql);

    // SAFETY: Executes forward-only WQL query against connected WMI namespace.
    let enumerator = unsafe {
        services.ExecQuery(
            &lang,
            &query_bstr,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "ExecQuery",
        message: format!("{namespace} | {wql}: {e}"),
    })?;

    // SAFETY: Sets impersonation blanket on the enumerator proxy as well.
    let _ = unsafe {
        CoSetProxyBlanket(
            &enumerator,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    };

    let mut rows = Vec::new();
    loop {
        let mut objs: [Option<IWbemClassObject>; 1] = [None];
        let mut returned = 0u32;
        // SAFETY: Pulls next object from WMI enumerator.
        let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned) };
        if hr.is_err() {
            return Err(HwError::Wmi {
                op: "IEnumWbemClassObject::Next",
                message: format!("HRESULT 0x{:08X}: {}", hr.0 as u32, hr.message()),
            });
        }
        if returned == 0 {
            break;
        }
        if let Some(obj) = objs[0].take() {
            rows.push(extract_properties(&obj)?);
        }
    }
    Ok(rows)
}

pub fn call_method(
    namespace: &str,
    wql: &str,
    method_name: &str,
    params: &[(&str, WmiValue)],
) -> Result<WmiRow, HwError> {
    let _com = ComGuard::init()?;
    let services = connect_namespace(namespace)?;
    let lang = BSTR::from("WQL");
    let query_bstr = BSTR::from(wql);

    // SAFETY: Finds target WMI instance to invoke method on.
    let enumerator = unsafe {
        services.ExecQuery(
            &lang,
            &query_bstr,
            WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
            None,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "ExecQuery(call_method)",
        message: format!("{namespace} | {wql}: {e}"),
    })?;

    let _ = unsafe {
        CoSetProxyBlanket(
            &enumerator,
            RPC_C_AUTHN_WINNT,
            RPC_C_AUTHZ_NONE,
            None,
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        )
    };
    let mut objs: [Option<IWbemClassObject>; 1] = [None];
    let mut returned = 0u32;
    // SAFETY: Pulls first matching WMI instance.
    let hr = unsafe { enumerator.Next(WBEM_INFINITE, &mut objs, &mut returned) };
    if hr.is_err() {
        return Err(HwError::Wmi {
            op: "IEnumWbemClassObject::Next(call_method)",
            message: format!("HRESULT 0x{:08X}: {}", hr.0 as u32, hr.message()),
        });
    }
    let Some(instance) = objs[0].take() else {
        return Err(HwError::Unsupported(format!(
            "no WMI instance found for {namespace} | {wql}"
        )));
    };

    let rel_path = get_string_prop(&instance, "__RELPATH")?;
    let class_name = get_string_prop(&instance, "__CLASS")?;

    let mut class_obj: Option<IWbemClassObject> = None;
    let class_bstr = BSTR::from(class_name.as_str());
    // SAFETY: Retrieves WMI class definition to inspect input parameters for `method_name`.
    unsafe {
        services.GetObject(
            &class_bstr,
            Default::default(),
            None,
            Some(&mut class_obj),
            None,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "GetObject",
        message: format!("{class_name}: {e}"),
    })?;
    let Some(class_def) = class_obj else {
        return Err(HwError::Wmi {
            op: "GetObject",
            message: format!("class object null for {class_name}"),
        });
    };

    let method_wide = to_wide_null(method_name);
    let mut in_sig: Option<IWbemClassObject> = None;
    // SAFETY: Fetches input parameter signature for `method_name`.
    unsafe {
        class_def.GetMethod(
            PCWSTR(method_wide.as_ptr()),
            0,
            &mut in_sig,
            std::ptr::null_mut(),
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "GetMethod",
        message: format!("{class_name}.{method_name}: {e}"),
    })?;

    let in_instance = if let Some(sig) = in_sig {
        // SAFETY: Spawns concrete input parameter bag from method signature.
        let bag = unsafe { sig.SpawnInstance(0) }.map_err(|e| HwError::Wmi {
            op: "SpawnInstance",
            message: e.to_string(),
        })?;
        for (name, val) in params {
            put_property(&bag, name, val)?;
        }
        Some(bag)
    } else {
        None
    };

    let mut out_params: Option<IWbemClassObject> = None;
    let rel_bstr = BSTR::from(rel_path.as_str());
    let method_bstr = BSTR::from(method_name);

    // SAFETY: Invokes WMI method synchronously on `rel_path` with prepared `in_instance`.
    unsafe {
        services.ExecMethod(
            &rel_bstr,
            &method_bstr,
            Default::default(),
            None,
            in_instance.as_ref(),
            Some(&mut out_params),
            None,
        )
    }
    .map_err(|e| HwError::Wmi {
        op: "ExecMethod",
        message: format!("{class_name}.{method_name}: {e}"),
    })?;

    match out_params {
        Some(out) => extract_properties(&out),
        None => Ok(WmiRow::new()),
    }
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn get_string_prop(obj: &IWbemClassObject, name: &str) -> Result<String, HwError> {
    let wide = to_wide_null(name);
    let mut var = VARIANT::default();
    // SAFETY: Reads named property into caller-owned `VARIANT`.
    unsafe { obj.Get(PCWSTR(wide.as_ptr()), 0, &mut var, None, None) }.map_err(|e| {
        HwError::Wmi {
            op: "IWbemClassObject::Get",
            message: format!("{name}: {e}"),
        }
    })?;
    let val = variant_to_wmi_value(&var);
    // SAFETY: Releases VARIANT resources after conversion.
    unsafe {
        let _ = VariantClear(&mut var);
    }
    val.as_str()
        .map(str::to_string)
        .ok_or_else(|| HwError::Wmi {
            op: "get_string_prop",
            message: format!("property '{name}' is not a string"),
        })
}

fn put_property(obj: &IWbemClassObject, name: &str, value: &WmiValue) -> Result<(), HwError> {
    let wide = to_wide_null(name);
    let mut var = wmi_value_to_variant(value)?;
    // SAFETY: Writes VARIANT into WMI input parameter bag, then clears our VARIANT copy.
    let res = unsafe { obj.Put(PCWSTR(wide.as_ptr()), 0, &var, 0) };
    unsafe {
        let _ = VariantClear(&mut var);
    }
    res.map_err(|e| HwError::Wmi {
        op: "IWbemClassObject::Put",
        message: format!("{name}: {e}"),
    })
}

fn extract_properties(obj: &IWbemClassObject) -> Result<WmiRow, HwError> {
    let mut row = WmiRow::new();
    // SAFETY: Begins enumeration of non-system properties on `obj`.
    unsafe { obj.BeginEnumeration(WBEM_FLAG_NONSYSTEM_ONLY.0) }.map_err(|e| HwError::Wmi {
        op: "BeginEnumeration",
        message: e.to_string(),
    })?;

    loop {
        let mut name = BSTR::new();
        let mut var = VARIANT::default();
        // SAFETY: Pulls next property name and value from `obj`.
        let hr = unsafe {
            obj.Next(
                0,
                &mut name,
                &mut var,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if hr.is_err() || name.is_empty() {
            unsafe {
                let _ = VariantClear(&mut var);
            }
            break;
        }
        let key = String::from_utf16_lossy(&name);
        let val = variant_to_wmi_value(&var);
        unsafe {
            let _ = VariantClear(&mut var);
        }
        row.insert(key, val);
    }

    // SAFETY: Balances `BeginEnumeration`.
    unsafe {
        let _ = obj.EndEnumeration();
    }
    Ok(row)
}

fn wmi_value_to_variant(value: &WmiValue) -> Result<VARIANT, HwError> {
    match value {
        WmiValue::Null => Ok(VARIANT::default()),
        WmiValue::Bool(b) => Ok(VARIANT::from(*b)),
        WmiValue::U8(v) => Ok(VARIANT::from(*v)),
        WmiValue::I32(v) => Ok(VARIANT::from(*v)),
        // WMI Automation requires VT_I4 for uint32/int32 MOF parameters (`Put` rejects VT_UI4).
        WmiValue::U32(v) => Ok(VARIANT::from(*v as i32)),
        WmiValue::I64(v) => Ok(VARIANT::from(*v)),
        WmiValue::U64(v) => Ok(VARIANT::from(*v)),
        WmiValue::String(s) => Ok(VARIANT::from(s.as_str())),
        WmiValue::Bytes(bytes) => bytes_to_variant(bytes),
        WmiValue::U16Array(vals) => {
            let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_le_bytes()).collect();
            bytes_to_variant(&bytes)
        }
        WmiValue::I32Array(_) | WmiValue::U32Array(_) => Err(HwError::InvalidInput(
            "integer array input parameters are not yet implemented".to_string(),
        )),
    }
}

fn bytes_to_variant(bytes: &[u8]) -> Result<VARIANT, HwError> {
    // SAFETY: Allocates 1D `VT_UI1` SAFEARRAY and copies `bytes` into it.
    let psa = unsafe { SafeArrayCreateVector(VT_UI1, 0, bytes.len() as u32) };
    if psa.is_null() {
        return Err(HwError::Wmi {
            op: "SafeArrayCreateVector",
            message: "failed to allocate byte SAFEARRAY".to_string(),
        });
    }

    let mut data_ptr: *mut c_void = std::ptr::null_mut();
    // SAFETY: Locks SAFEARRAY buffer, copies `bytes`, unlocks; destroys on failure.
    if let Err(e) = unsafe { SafeArrayAccessData(psa, &mut data_ptr) } {
        unsafe {
            let _ = SafeArrayDestroy(psa);
        }
        return Err(HwError::Wmi {
            op: "SafeArrayAccessData",
            message: e.to_string(),
        });
    }
    if !bytes.is_empty() && !data_ptr.is_null() {
        // SAFETY: `data_ptr` has `bytes.len()` allocated bytes.
        unsafe {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), data_ptr.cast::<u8>(), bytes.len());
        }
    }
    // SAFETY: Unlocks SAFEARRAY data pointer.
    let _ = unsafe { SafeArrayUnaccessData(psa) };

    let mut var = VARIANT::default();
    // SAFETY: Populates raw `VARIANT` union with `VT_ARRAY | VT_UI1` owning `psa`.
    unsafe {
        (*var.Anonymous.Anonymous).vt = VARENUM(VT_ARRAY.0 | VT_UI1.0);
        (*var.Anonymous.Anonymous).Anonymous.parray = psa;
    }
    Ok(var)
}

fn variant_to_wmi_value(var: &VARIANT) -> WmiValue {
    // SAFETY: Inspects tagged union `vt` before reading matching union member.
    unsafe {
        let inner = &*var.Anonymous.Anonymous;
        let vt = inner.vt;

        if vt == VT_EMPTY || vt == VT_NULL {
            return WmiValue::Null;
        }
        if (vt.0 & VT_ARRAY.0) != 0 {
            let elem_vt = VARENUM(vt.0 & !VT_ARRAY.0);
            let psa = inner.Anonymous.parray;
            return safearray_to_wmi_value(psa, elem_vt);
        }

        match vt {
            VT_BOOL => WmiValue::Bool(inner.Anonymous.boolVal.as_bool()),
            VT_I1 => WmiValue::I32(i32::from(inner.Anonymous.cVal)),
            VT_UI1 => WmiValue::U32(u32::from(inner.Anonymous.bVal)),
            VT_I2 => WmiValue::I32(i32::from(inner.Anonymous.iVal)),
            VT_UI2 => WmiValue::U32(u32::from(inner.Anonymous.uiVal)),
            VT_I4 => WmiValue::I32(inner.Anonymous.lVal),
            VT_UI4 => WmiValue::U32(inner.Anonymous.ulVal),
            VT_I8 => WmiValue::I64(inner.Anonymous.llVal),
            VT_UI8 => WmiValue::U64(inner.Anonymous.ullVal),
            VT_BSTR => {
                let s = String::from_utf16_lossy(&inner.Anonymous.bstrVal);
                WmiValue::String(s)
            }
            _ => WmiValue::Null,
        }
    }
}

unsafe fn safearray_to_wmi_value(psa: *mut SAFEARRAY, elem_vt: VARENUM) -> WmiValue {
    if psa.is_null() {
        return WmiValue::Null;
    }
    // SAFETY: Caller guarantees `psa` is a valid non-null SAFEARRAY pointer.
    let (Ok(lb), Ok(ub)) = (unsafe { SafeArrayGetLBound(psa, 1) }, unsafe {
        SafeArrayGetUBound(psa, 1)
    }) else {
        return WmiValue::Null;
    };
    if ub < lb {
        return WmiValue::Bytes(Vec::new());
    }
    let count = (ub - lb + 1) as usize;
    let mut data_ptr: *mut c_void = std::ptr::null_mut();
    // SAFETY: Locks SAFEARRAY buffer for reading and unlocks before returning.
    if unsafe { SafeArrayAccessData(psa, &mut data_ptr) }.is_err() || data_ptr.is_null() {
        return WmiValue::Null;
    }

    let result = match elem_vt {
        VT_UI1 => {
            // SAFETY: `count` contiguous `u8` elements.
            let slice = unsafe { std::slice::from_raw_parts(data_ptr.cast::<u8>(), count) };
            WmiValue::Bytes(slice.to_vec())
        }
        VT_UI2 => {
            // SAFETY: `count` contiguous `u16` elements.
            let slice = unsafe { std::slice::from_raw_parts(data_ptr.cast::<u16>(), count) };
            WmiValue::U16Array(slice.to_vec())
        }
        VT_I4 => {
            // SAFETY: `count` contiguous `i32` elements.
            let slice = unsafe { std::slice::from_raw_parts(data_ptr.cast::<i32>(), count) };
            WmiValue::I32Array(slice.to_vec())
        }
        VT_UI4 => {
            // SAFETY: `count` contiguous `u32` elements.
            let slice = unsafe { std::slice::from_raw_parts(data_ptr.cast::<u32>(), count) };
            WmiValue::U32Array(slice.to_vec())
        }
        _ => WmiValue::Null,
    };

    // SAFETY: Balances `SafeArrayAccessData`.
    unsafe {
        let _ = SafeArrayUnaccessData(psa);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_cimv2_bios_and_computer_product_query_succeeds() {
        let rows = query(
            NS_CIMV2,
            "SELECT Vendor, Name, Version FROM Win32_ComputerSystemProduct",
        );
        assert!(
            rows.is_ok(),
            "Win32_ComputerSystemProduct WMI query failed: {rows:?}"
        );
        if let Ok(list) = rows {
            assert!(
                !list.is_empty(),
                "expected at least one ComputerSystemProduct row"
            );
            assert!(list[0].contains_key("Vendor"));
            assert!(list[0].contains_key("Name"));
        }
    }

    #[test]
    fn live_wmi_exists_on_fresh_thread_releases_com_before_uninit() {
        // Regression test: previously `query_first_object` returned COM pointers out of
        // `ComGuard`'s scope, causing `0xC0000005` on `IUnknown::Release` after `CoUninitialize`.
        let handle =
            std::thread::spawn(|| exists(NS_CIMV2, "SELECT Name FROM Win32_ComputerSystemProduct"));
        let found = handle.join().unwrap_or(false);
        assert!(found, "Win32_ComputerSystemProduct should exist via WMI");
    }
}
