use super::*;
#[test]
fn publication_receipt_requires_all_transfers_and_uses_final_receipt() {
    let sequence = std::cell::Cell::new(41);
    assert_eq!(
        publish_checked(
            Some(40),
            || sequence.get(),
            || panic!("stale publication"),
            || panic!("stale receipt"),
        )
        .unwrap(),
        None
    );
    assert_eq!(
        publish_checked(
            Some(41),
            || sequence.get(),
            || {
                sequence.set(44);
                Ok(())
            },
            || {
                assert_eq!(sequence.get(), 44);
                // The final receipt may differ from the value after SetClipboardData but before close.
                sequence.set(46);
                Ok(Some(sequence.get()))
            },
        )
        .unwrap(),
        Some(46)
    );
    assert!(publish_checked(
        Some(46),
        || sequence.get(),
        || {
            sequence.set(45);
            Err(Error::new(E_FAIL, "partial transfer"))
        },
        || panic!("partial publication cannot bind content"),
    )
    .is_err());
    assert_eq!(
        publish_checked(None, || unreachable!(), || Ok(()), || Ok(None)).unwrap(),
        None
    );
    assert!(publish_checked(
        None,
        || unreachable!(),
        || Ok(()),
        || Err(Error::new(E_FAIL, "receipt lock failed"))
    )
    .is_err());
    let owner = HWND(1usize as *mut _);
    let other = HWND(2usize as *mut _);
    let seq = std::cell::Cell::new(9);
    assert_eq!(
        confirm_receipt(owner, || seq.get(), || Some(owner)),
        Some(9)
    );
    assert_eq!(confirm_receipt(owner, || seq.get(), || Some(other)), None);
    assert_eq!(confirm_receipt(owner, || seq.get(), || None), None);
    assert_eq!(confirm_receipt(owner, || 0, || Some(owner)), None);
    assert_eq!(
        confirm_receipt(
            owner,
            || {
                seq.set(seq.get() + 1);
                seq.get()
            },
            || Some(owner)
        ),
        None
    );
}
#[test]
fn final_sequence_guard_rejects_changes_without_reading_clipboard_contents() {
    assert!(sequence_allows(None, || panic!(
        "unguarded synchronous path does not query"
    )));
    assert!(sequence_allows(Some(17), || 17));
    assert!(!sequence_allows(Some(17), || 18));
    assert!(sequence_allows(Some(0), || 0));
}
#[test]
fn file_list_is_prepared_with_image_formats_without_opening_clipboard() {
    let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
    png.extend_from_slice(&1u32.to_be_bytes());
    png.extend_from_slice(&1u32.to_be_bytes());
    let mut dibv5 = vec![0; 128];
    dibv5[0..4].copy_from_slice(&124u32.to_le_bytes());
    dibv5[4..8].copy_from_slice(&1u32.to_le_bytes());
    dibv5[8..12].copy_from_slice(&(-1i32).to_le_bytes());
    let payload = super::super::clipboard_bitmap::Payload {
        png: png.into(),
        dibv5: dibv5.into(),
    };
    let paths = vec![std::path::PathBuf::from("C:/不存在/图片🙂.png")];
    let expected = super::super::paste_input::file::encode(&paths).unwrap();
    unsafe {
        let all = prepare_formats(&payload, &paths).unwrap();
        let memory = all.files.as_ref().unwrap().memory.as_ref().unwrap().0;
        let pointer = GlobalLock(memory);
        assert!(!pointer.is_null());
        let lock = Locked(memory);
        assert_eq!(
            std::slice::from_raw_parts(pointer.cast::<u8>(), expected.len()),
            expected
        );
        drop(lock);
        drop(all); // Prepared reclaims every HGLOBAL not yet transferred.
        assert!(prepare_formats(&payload, &[]).unwrap().files.is_none());
        assert!(prepare_formats(&payload, &[std::path::PathBuf::from("relative.png")]).is_err());
        let mut wrong_dim = payload.dibv5.to_vec();
        wrong_dim[4..8].copy_from_slice(&2u32.to_le_bytes());
        assert!(prepare_formats(
            &super::super::clipboard_bitmap::Payload {
                png: payload.png.clone(),
                dibv5: wrong_dim.into(),
            },
            &[]
        )
        .is_err());
        assert!(prepare_formats(
            &super::super::clipboard_bitmap::Payload {
                png: payload.png.clone(),
                dibv5: payload.dibv5[..124].to_vec().into(),
            },
            &[]
        )
        .is_err());
        let mut wrong_header = payload.dibv5.to_vec();
        wrong_header[0..4].copy_from_slice(&40u32.to_le_bytes());
        assert!(prepare_formats(
            &super::super::clipboard_bitmap::Payload {
                png: payload.png.clone(),
                dibv5: wrong_header.into(),
            },
            &[]
        )
        .is_err());
    }
}
#[test]
fn cropped_dib_has_exact_header_and_top_down_opaque_bgra_without_clipboard_access() {
    let image = Image {
        width: 3,
        height: 2,
        pixels: (0..24).collect::<Vec<u8>>().into(),
    };
    let rect = RECT {
        left: 1,
        top: 0,
        right: 3,
        bottom: 2,
    };
    let mut bytes = vec![0; dib_size(&image, rect).unwrap()];
    encode_dib(&image, rect, &mut bytes).unwrap();
    assert_eq!(bytes.len(), 56);
    assert_eq!(&bytes[..4], &40u32.to_le_bytes());
    assert_eq!(&bytes[4..8], &2i32.to_le_bytes());
    assert_eq!(&bytes[8..12], &(-2i32).to_le_bytes());
    assert_eq!(&bytes[12..16], &[1, 0, 32, 0]);
    assert_eq!(
        &bytes[40..],
        &[4, 5, 6, 255, 8, 9, 10, 255, 16, 17, 18, 255, 20, 21, 22, 255]
    );
    assert!(encode_dib(&image, rect, &mut bytes[..55]).is_err());
    assert!(dib_size(&image, RECT { left: -1, ..rect }).is_err());
}
