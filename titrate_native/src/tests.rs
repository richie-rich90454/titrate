use super::print::{titrate_free, titrate_string_concat};
use super::*;

    #[test]
    fn concat_two_strings() {
        let a = b"Hello, ";
        let b = b"World!";
        let mut out_len: i64 = 0;
        let ptr = unsafe {
            titrate_string_concat(
                a.len() as i64,
                a.as_ptr(),
                b.len() as i64,
                b.as_ptr(),
                &mut out_len,
            )
        };
        assert_eq!(out_len, (a.len() + b.len()) as i64);
        let combined = unsafe { std::slice::from_raw_parts(ptr, out_len as usize) };
        assert_eq!(combined, b"Hello, World!");
        unsafe { titrate_free(ptr) };
    }

    #[test]
    fn concat_empty_inputs() {
        let mut out_len: i64 = -1;
        let ptr = unsafe {
            titrate_string_concat(0, std::ptr::null(), -1, std::ptr::null(), &mut out_len)
        };
        assert_eq!(out_len, 0);
        unsafe { titrate_free(ptr) };
    }

    #[test]
    fn bogus_array_handle_is_not_dereferenced() {
        // A handle id passed where an array is expected must yield an empty
        // array, not an attempt to read elements from address 1.
        let tv = TitrateValue {
            tag: TV_ARRAY,
            _pad: 0,
            payload: TitratePayload {
                array: TitrateArray {
                    len: 4,
                    data: 1usize as *mut TitrateValue,
                },
            },
        };
        assert!(matches!(titrate_to_value(&tv), Value::Array { elements } if elements.is_empty()));
    }

    #[test]
    fn bogus_string_handle_is_not_dereferenced() {
        let tv = TitrateValue {
            tag: TV_STRING,
            _pad: 0,
            payload: TitratePayload {
                string: TitrateString {
                    len: i64::MAX,
                    ptr: 1usize as *mut u8,
                },
            },
        };
        assert!(matches!(titrate_to_value(&tv), Value::String(s) if s.is_empty()));
    }

    #[test]
    fn serialize_int() {
        let v = Value::Int(42);
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 8); // 4 tag + 4 int
        assert_eq!(buf[0], 1); // TAG_INT
        let (v2, n2) = deserialize_value(&buf).unwrap();
        assert_eq!(n2, 8);
        assert!(matches!(v2, Value::Int(42)));
    }

    #[test]
    fn serialize_long() {
        let v = Value::Long(1234567890);
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 12); // 4 tag + 8 long
        let (v2, _) = deserialize_value(&buf).unwrap();
        assert!(matches!(v2, Value::Long(1234567890)));
    }

    #[test]
    // 3.14 is the exact round-trip fixture value, not an approximation of PI.
    #[allow(clippy::approx_constant)]
    fn serialize_double() {
        let v = Value::Double(3.14);
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 12); // 4 tag + 8 double
        let (v2, _) = deserialize_value(&buf).unwrap();
        match v2 {
            Value::Double(d) => assert!((d - 3.14).abs() < 0.001),
            _ => panic!("expected double"),
        }
    }

    #[test]
    fn serialize_bool() {
        let v = Value::Bool(true);
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 5); // 4 tag + 1 bool
        let (v2, _) = deserialize_value(&buf).unwrap();
        assert!(matches!(v2, Value::Bool(true)));
    }

    #[test]
    fn serialize_string() {
        let v = Value::String(Rc::new("hello".to_string()));
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 4 + 8 + 5); // 4 tag + 8 len + 5 bytes
        let (v2, _) = deserialize_value(&buf).unwrap();
        match v2 {
            Value::String(s) => assert_eq!(*s, "hello"),
            _ => panic!("expected string"),
        }
    }

    #[test]
    fn serialize_null() {
        let v = Value::Null;
        let mut buf = vec![0u8; 128];
        let n = serialize_value(&v, &mut buf);
        assert_eq!(n, 4); // just tag
        let (v2, _) = deserialize_value(&buf).unwrap();
        assert!(matches!(v2, Value::Null));
    }

    #[test]
    fn serialize_result_ok() {
        let v = Value::ResultOk(Box::new(Value::Int(99)));
        let mut buf = vec![0u8; 128];
        let _n = serialize_value(&v, &mut buf);
        let (v2, _) = deserialize_value(&buf).unwrap();
        match v2 {
            Value::ResultOk(inner) => assert!(matches!(*inner, Value::Int(99))),
            _ => panic!("expected ResultOk"),
        }
    }

    #[test]
    fn serialize_array() {
        let v = Value::Array {
            elements: vec![Value::Int(1), Value::Int(2), Value::Int(3)],
        };
        let mut buf = vec![0u8; 256];
        let _n = serialize_value(&v, &mut buf);
        let (v2, _) = deserialize_value(&buf).unwrap();
        match v2 {
            Value::Array { elements } => {
                assert_eq!(elements.len(), 3);
                assert!(matches!(elements[0], Value::Int(1)));
            }
            _ => panic!("expected Array"),
        }
    }

    #[test]
    fn native_call_math_sqrt() {
        // Serialize argument: double 16.0
        let arg = Value::Double(16.0);
        let mut arg_buf = vec![0u8; 128];
        let _arg_size = serialize_value(&arg, &mut arg_buf);

        let name = b"Math_sqrt";
        let mut result_buf = vec![0u8; 256];
        let mut result_cap: i64 = result_buf.len() as i64;

        let rc = unsafe {
            titrate_native_call_v2(
                name.as_ptr(),
                name.len() as i64,
                arg_buf.as_ptr(),
                1,
                _arg_size as i64,
                result_buf.as_mut_ptr(),
                &mut result_cap,
            )
        };
        assert_eq!(rc, 0);
        // Result should be a double ~4.0
        let (val, _) = deserialize_value(&result_buf).unwrap();
        match val {
            Value::Double(d) => assert!((d - 4.0).abs() < 0.001),
            other => panic!("expected double, got {:?}", other),
        }
    }

    #[test]
    fn native_call_string_length() {
        let arg = Value::String(Rc::new("hello".to_string()));
        let mut arg_buf = vec![0u8; 256];
        let _arg_size = serialize_value(&arg, &mut arg_buf);

        let name = b"String_length";
        let mut result_buf = vec![0u8; 256];
        let mut result_cap: i64 = result_buf.len() as i64;

        let rc = unsafe {
            titrate_native_call_v2(
                name.as_ptr(),
                name.len() as i64,
                arg_buf.as_ptr(),
                1,
                _arg_size as i64,
                result_buf.as_mut_ptr(),
                &mut result_cap,
            )
        };
        assert_eq!(rc, 0);
        let (val, _) = deserialize_value(&result_buf).unwrap();
        match val {
            Value::Int(5) => {}
            Value::Long(5) => {}
            other => panic!("expected 5, got {:?}", other),
        }
    }

    #[test]
    fn native_call_unknown() {
        let name = b"NoSuchFunction";
        let arg_buf = [0u8; 4];
        let mut result_buf = vec![0u8; 256];
        let mut result_cap: i64 = result_buf.len() as i64;

        let rc = unsafe {
            titrate_native_call_v2(
                name.as_ptr(),
                name.len() as i64,
                arg_buf.as_ptr(),
                0,
                arg_buf.len() as i64,
                result_buf.as_mut_ptr(),
                &mut result_cap,
            )
        };
        assert_eq!(rc, 1);
    }

    // --- TitrateValue round-trip tests ---

    #[test]
    fn tv_roundtrip_int() {
        let v = Value::Int(-12345);
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_INT);
        let back = titrate_to_value(&tv);
        assert!(matches!(back, Value::Int(-12345)));
    }

    #[test]
    fn tv_roundtrip_long() {
        let v = Value::Long(0x7FFF_FFFF_FFFF_FFFF);
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_LONG);
        let back = titrate_to_value(&tv);
        assert!(matches!(back, Value::Long(0x7FFF_FFFF_FFFF_FFFF)));
    }

    #[test]
    fn tv_roundtrip_double() {
        let v = Value::Double(std::f64::consts::PI);
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_DOUBLE);
        let back = titrate_to_value(&tv);
        match back {
            Value::Double(d) => assert_eq!(d, std::f64::consts::PI),
            _ => panic!("expected double"),
        }
    }

    #[test]
    fn tv_roundtrip_bool() {
        let v = Value::Bool(true);
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_BOOL);
        assert!(matches!(titrate_to_value(&tv), Value::Bool(true)));

        let v = Value::Bool(false);
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_BOOL);
        assert!(matches!(titrate_to_value(&tv), Value::Bool(false)));
    }

    #[test]
    fn tv_roundtrip_char() {
        let v = Value::Char('A');
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_CHAR);
        assert!(matches!(titrate_to_value(&tv), Value::Char('A')));
    }

    #[test]
    fn tv_roundtrip_string() {
        let v = Value::String(Rc::new("hello world".to_string()));
        let mut tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_STRING);
        let back = titrate_to_value(&tv);
        match back {
            Value::String(s) => assert_eq!(*s, "hello world"),
            _ => panic!("expected string"),
        }
        free_titrate_value(&mut tv);
    }

    #[test]
    fn tv_roundtrip_array() {
        let v = Value::Array {
            elements: vec![Value::Int(1), Value::Int(2), Value::Int(3)],
        };
        let mut tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_ARRAY);
        let back = titrate_to_value(&tv);
        match back {
            Value::Array { elements } => {
                assert_eq!(elements.len(), 3);
                assert!(matches!(elements[0], Value::Int(1)));
                assert!(matches!(elements[2], Value::Int(3)));
            }
            _ => panic!("expected array"),
        }
        free_titrate_value(&mut tv);
    }

    #[test]
    fn tv_roundtrip_void_null() {
        let tv = value_to_titrate(&Value::Void);
        assert_eq!(tv.tag, TV_VOID);
        assert!(matches!(titrate_to_value(&tv), Value::Void));

        let tv = value_to_titrate(&Value::Null);
        assert_eq!(tv.tag, TV_NULL);
        assert!(matches!(titrate_to_value(&tv), Value::Null));
    }

    #[test]
    fn tv_roundtrip_result_ok() {
        let v = Value::ResultOk(Box::new(Value::Int(99)));
        let tv = value_to_titrate(&v);
        assert_eq!(tv.tag, TV_RESULT_OK);
        let back = titrate_to_value(&tv);
        match back {
            Value::ResultOk(inner) => assert!(matches!(*inner, Value::Int(99))),
            _ => panic!("expected ResultOk"),
        }
    }

    #[test]
    fn args_to_values_basic() {
        let args = vec![
            value_to_titrate(&Value::Int(10)),
            value_to_titrate(&Value::Double(2.5)),
        ];
        let vals = args_to_values(&args);
        assert_eq!(vals.len(), 2);
        assert!(matches!(vals[0], Value::Int(10)));
        match &vals[1] {
            Value::Double(d) => assert!((d - 2.5).abs() < 1e-12),
            _ => panic!("expected double"),
        }
    }

    #[test]
    fn native_error_message_materializes_catch_payload() {
        let id = register_handle(Value::ResultErr(Box::new(Value::String(
            std::rc::Rc::new("boom".to_string()),
        ))));
        let slot = unsafe { titrate_error_message(id) } as *mut TitrateString;
        assert!(!slot.is_null(), "an error handle must yield a payload slot");
        let s = unsafe { *slot };
        let msg = unsafe { std::slice::from_raw_parts(s.ptr, s.len as usize) };
        assert_eq!(msg, b"boom");
    }

    #[test]
    fn titrate_value_size_matches_llvm() {
        // LLVM defines TitrateValue as { i32, i32, [16 x i8] } = 24 bytes.
        assert_eq!(
            std::mem::size_of::<TitrateValue>(),
            24,
            "TitrateValue must be 24 bytes to match LLVM layout"
        );
        assert_eq!(
            std::mem::align_of::<TitrateValue>(),
            8,
            "TitrateValue alignment must be 8"
        );
    }

    #[test]
    fn dir_remove_native_wrapper_reports_true_on_success() {
        // The native itself returns Bool(true); this checks the whole
        // TitrateValue -> Value -> native -> TitrateValue round trip the
        // compiled caller sees.
        let dir = std::env::temp_dir().join(format!(
            "titrate_native_dir_remove_{}_{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&dir).expect("create test dir");
        let arg = value_to_titrate(&Value::String(Rc::new(dir.to_string_lossy().into_owned())));
        let result = unsafe { wrappers::native_wrapper("Dir_remove", &arg, 1) };
        assert_eq!(result.tag, TV_BOOL, "Dir_remove must return a Bool");
        match titrate_to_value(&result) {
            Value::Bool(b) => assert!(b, "Dir_remove must report success"),
            other => panic!("expected Bool, got {:?}", other),
        }
        assert!(!dir.exists(), "directory should be gone");
    }

    #[test]
    fn handle_ids_are_nonzero_and_round_trip() {
        // Generated IR carries a handle as an opaque pointer; id 0 would
        // become a null pointer and a valid object would compare equal to null.
        let id = register_handle(Value::Int(7));
        assert!(id > 0, "handle ids must not be zero");
        assert!(matches!(lookup_handle(id), Some(Value::Int(7))));
        assert!(lookup_handle(0).is_none());
    }

    #[test]
    fn nested_hashmap_through_arraylist_bridge() {
        use trc::bytecode::vm::natives::lookup_builtin_native;
        let pair = |k: &str, v: &str| Value::Array {
            elements: vec![
                Value::String(Rc::new(k.to_string())),
                Value::String(Rc::new(v.to_string())),
            ],
        };
        let inner = Value::Array { elements: vec![pair("a", "1"), pair("b", "2")] };
        let list = Value::Array { elements: vec![inner.clone()] };
        // HashMap_get return -> TV_ARRAY
        let tv_list = value_to_titrate(&list);
        // inlined ArrayList_get reads element 0 payload
        let arr = unsafe { tv_list.payload.array };
        let elem0 = unsafe { std::ptr::read_unaligned(arr.data.add(0)) };
        assert_eq!(elem0.tag, TV_ARRAY, "element 0 tag");
        let inner_arr = unsafe { elem0.payload.array };
        // HashMap_size(inner_arr)
        let arg = TitrateValue {
            tag: TV_ARRAY,
            _pad: 0,
            payload: TitratePayload { array: inner_arr },
        };
        let size = unsafe { wrappers::native_wrapper("HashMap_size", &arg, 1) };
        let back = titrate_to_value(&size);
        match back {
            Value::Int(n) => assert_eq!(n, 2, "inner map size"),
            other => panic!("expected Int, got {:?}", other),
        }
        // And the full path: titrate_to_value of the list then ArrayList_get native
        let back_list = titrate_to_value(&tv_list);
        let al_get = lookup_builtin_native("ArrayList_get").unwrap();
        let el = al_get(&[back_list, Value::Int(0)]).unwrap();
        let hm_size = lookup_builtin_native("HashMap_size").unwrap();
        match hm_size(&[el]).unwrap() {
            Value::Int(n) => assert_eq!(n, 2, "full path inner map size"),
            other => panic!("expected Int, got {:?}", other),
        }
    }

    #[test]
    fn integer_parse_or_wrapper_returns_default_on_invalid() {
        let invalid = [
            value_to_titrate(&Value::String(Rc::new("abc".to_string()))),
            value_to_titrate(&Value::Int(-1)),
        ];
        let tv = unsafe { wrappers::native_wrapper("Integer_parseOr", invalid.as_ptr(), 2) };
        assert!(
            matches!(titrate_to_value(&tv), Value::Int(-1)),
            "an invalid string must yield the default, not a garbage int"
        );

        let valid = [
            value_to_titrate(&Value::String(Rc::new("42".to_string()))),
            value_to_titrate(&Value::Int(-1)),
        ];
        let tv = unsafe { wrappers::native_wrapper("Integer_parseOr", valid.as_ptr(), 2) };
        assert!(matches!(titrate_to_value(&tv), Value::Int(42)));
    }

    #[test]
    fn failed_parse_int_surfaces_as_result_err() {
        // A native failure crosses the ABI as TV_RESULT_ERR so the compiled
        // caller can raise it; unmarshalling it as an int would hand back the
        // handle id as if it were the parsed value.
        let args = [value_to_titrate(&Value::String(Rc::new("not a number".to_string())))];
        let tv = unsafe { wrappers::native_wrapper("Integer_parseInt", args.as_ptr(), 1) };
        assert_eq!(tv.tag, TV_RESULT_ERR, "a failed parse must not look like a value");
        match titrate_to_value(&tv) {
            Value::ResultErr(inner) => match *inner {
                Value::String(msg) => assert!(msg.contains("not a number")),
                other => panic!("expected string error, got {:?}", other),
            },
            other => panic!("expected ResultErr, got {:?}", other),
        }
    }

    #[test]
    fn atomic_ref_wrapper_keeps_exact_value_across_get_set() {
        let arg = value_to_titrate(&Value::String(Rc::new("hello".to_string())));
        let handle = unsafe { wrappers::native_wrapper("AtomicRef_new", &arg, 1) };
        assert_eq!(handle.tag, TV_LONG, "AtomicRef_new returns a handle");

        let got = unsafe { wrappers::native_wrapper("AtomicRef_get", &handle, 1) };
        match titrate_to_value(&got) {
            Value::String(s) => assert_eq!(*s, "hello"),
            other => panic!("expected stored string, got {:?}", other),
        }

        let set_args = [
            handle,
            value_to_titrate(&Value::String(Rc::new("world".to_string()))),
        ];
        unsafe { wrappers::native_wrapper("AtomicRef_set", set_args.as_ptr(), 2) };
        let got = unsafe { wrappers::native_wrapper("AtomicRef_get", &handle, 1) };
        match titrate_to_value(&got) {
            Value::String(s) => assert_eq!(*s, "world"),
            other => panic!("expected updated string, got {:?}", other),
        }
    }

    #[test]
    fn compiled_object_variant_round_trips_as_object() {
        // A compiled class object crosses as a raw pointer under
        // TV_COMPILED_OBJECT. The runtime must remember it so the return path
        // can restore the object tag instead of handing back a plain long
        // (which loses the instance and makes field reads see 0).
        let object = 0x7fff_0000_2000i64;
        let tv = tv_scalar(TV_COMPILED_OBJECT, object);
        let value = titrate_to_value(&tv);
        assert!(matches!(value, Value::Long(p) if p == object));

        let back = value_to_titrate(&value);
        assert_eq!(back.tag, TV_COMPILED_OBJECT);
        assert_eq!(unsafe { back.payload.long_val }, object);
    }

    #[test]
    fn ordinary_long_stays_a_scalar() {
        // Only addresses seen as compiled objects are re-tagged; an unrelated
        // long in the same thread-local set's neighbourhood stays TV_LONG.
        let plain = 0x7fff_0000_1000i64;
        let value = Value::Long(plain);
        let tv = value_to_titrate(&value);
        assert_eq!(tv.tag, TV_LONG);
        assert_eq!(unsafe { tv.payload.long_val }, plain);

        // A null / small pointer is never recorded as an object.
        let low = titrate_to_value(&tv_scalar(TV_COMPILED_OBJECT, 1));
        assert!(matches!(low, Value::Long(1)));
        assert_eq!(value_to_titrate(&low).tag, TV_LONG);
    }
