type Rect = [f32; 4];

pub fn layout(weights: &[i64]) -> Vec<Rect> {
    let mut result = vec![[0.0; 4]; weights.len()];
    let entries: Vec<_> = weights
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, size)| *size > 0)
        .collect();
    split(&entries, [0.0, 0.0, 1.0, 1.0], &mut result);
    result
}

fn split(entries: &[(usize, i64)], rect: Rect, result: &mut [Rect]) {
    match entries {
        [] => return,
        [(index, _)] => {
            result[*index] = rect;
            return;
        }
        _ => {}
    }
    let sum: f64 = entries.iter().map(|(_, weight)| *weight as f64).sum();
    let mut left = 0.0;
    let mut middle = 0;
    while middle + 1 < entries.len() && left < sum / 2.0 {
        left += entries[middle].1 as f64;
        middle += 1;
    }
    let [x, y, width, height] = rect;
    let ratio = (left / sum) as f32;
    let (a, b) = if width >= height {
        let w = width * ratio;
        ([x, y, w, height], [x + w, y, width - w, height])
    } else {
        let h = height * ratio;
        ([x, y, width, h], [x, y + h, width, height - h])
    };
    split(&entries[..middle], a, result);
    split(&entries[middle..], b, result);
}

#[cfg(target_os = "android")]
mod bridge {
    use jni::{
        JNIEnv,
        objects::{JClass, JLongArray},
        sys::jfloatArray,
    };
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_diskmanagement_mobile_Treemap_layout(
        env: JNIEnv<'_>,
        _class: JClass<'_>,
        input: JLongArray<'_>,
    ) -> jfloatArray {
        let result = (|| {
            let mut weights = vec![0; env.get_array_length(&input)? as usize];
            env.get_long_array_region(&input, 0, &mut weights)?;
            let values: Vec<_> = super::layout(&weights).into_iter().flatten().collect();
            let output = env.new_float_array(values.len() as i32)?;
            env.set_float_array_region(&output, 0, &values)?;
            Ok::<_, jni::errors::Error>(output.into_raw())
        })();
        result.unwrap_or(std::ptr::null_mut())
    }
}

#[test]
fn test_area_and_empty() {
    assert!(layout(&[]).is_empty());
    let result = layout(&[60, 25, 15, 0]);
    for (tile, expected) in result.iter().zip([0.6, 0.25, 0.15, 0.0]) {
        assert!((tile[2] * tile[3] - expected).abs() < 0.0001);
        assert!(tile[0] + tile[2] <= 1.0001 && tile[1] + tile[3] <= 1.0001);
    }
}
