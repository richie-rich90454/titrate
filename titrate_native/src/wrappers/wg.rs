use super::native_wrapper;
use crate::TitrateValue;

#[no_mangle]
pub unsafe extern "C" fn titrate_StructExt_pack(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("StructExt_pack", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_StructExt_unpack(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("StructExt_unpack", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_StructExt_packInto(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("StructExt_packInto", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_StructExt_unpackFrom(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("StructExt_unpackFrom", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Random_nextDouble(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Random_nextDouble", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Random_nextInt(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Random_nextInt", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Subprocess_popenSpawn(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Subprocess_popenSpawn", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Subprocess_popenPid(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Subprocess_popenPid", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Subprocess_popenRunning(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Subprocess_popenRunning", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Subprocess_popenSignal(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Subprocess_popenSignal", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Subprocess_popenWait(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Subprocess_popenWait", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_AES_encrypt(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("AES_encrypt", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_AES_decrypt(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("AES_decrypt", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_AES_gcm_encrypt(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("AES_gcm_encrypt", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_AES_gcm_decrypt(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("AES_gcm_decrypt", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Imap_connect(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Imap_connect", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Imap_readLine(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Imap_readLine", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Imap_write(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Imap_write", args, arg_count) }
}

#[no_mangle]
pub unsafe extern "C" fn titrate_Imap_close(args: *const TitrateValue, arg_count: usize) -> TitrateValue {
    unsafe { native_wrapper("Imap_close", args, arg_count) }
}

