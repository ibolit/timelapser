use std::sync::mpsc;
use std::thread;
use std::time::Duration;
use std::{error::Error, process::exit};

use chrono::offset::Local;

use clap::{value_t, App, Arg};

use block2::RcBlock;
use chrono::TimeDelta;
use objc2::{msg_send, rc::Retained, ClassType};
use objc2_av_foundation::{
    AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureInput, AVCaptureOutput,
    AVCaptureSession, AVCaptureSessionPresetPhoto, AVCaptureStillImageOutput, AVMediaTypeVideo,
    AVVideoCodecKey,
};
use objc2_foundation::{NSArray, NSData, NSDictionary, NSError, NSString, NSURL};

use objc2::encode::{Encoding, RefEncode};

#[repr(C)]
#[allow(non_camel_case_types)]
struct opaqueCMSampleBuffer {
    _private: [u8; 0],
}

unsafe impl RefEncode for opaqueCMSampleBuffer {
    const ENCODING_REF: Encoding =
        Encoding::Pointer(&Encoding::Struct("opaqueCMSampleBuffer", &[]));
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let app = App::new("timelapser")
        .version("1.0")
        .arg(
            Arg::with_name("list")
                .short("l")
                .long("list")
                .takes_value(false)
                .conflicts_with_all(&["capture", "timeout"]),
        )
        .arg(
            Arg::with_name("capture")
                .short("c")
                .long("capture")
                .value_name("CAMERA")
                .required(false),
        )
        .arg(
            Arg::with_name("timeout")
                .short("t")
                .long("timeout")
                .value_name("MINUTES")
                .required(false)
                .requires("capture"),
        );

    let matches = app.get_matches();
    if matches.is_present("list") {
        list_cameras()?;
        exit(0);
    }

    let device_index = value_t!(matches, "capture", usize).unwrap_or_else(|e| e.exit());
    let timeout_seconds = value_t!(matches, "timeout", usize).unwrap_or_else(|e| e.exit()) as i64;

    let device = select_camera(device_index).expect("Failed to get the requested camera");
    let mut last_frame_moment = Local::now();
    loop {
        let next_shot = last_frame_moment + TimeDelta::minutes(timeout_seconds);
        let now_str = last_frame_moment.format("%Y-%m-%d_%H-%M-%S");
        capture_img(&device, &now_str.to_string())?;
        let time_to_sleep = next_shot - Local::now();
        last_frame_moment = next_shot;
        thread::sleep(time_to_sleep.to_std().unwrap());
    }
}

fn get_deivces() -> Result<Retained<NSArray<AVCaptureDevice>>, Box<dyn Error>> {
    unsafe {
        let media_type = AVMediaTypeVideo.ok_or("AVMediaTypeVideo unavailable")?;

        #[allow(deprecated)]
        let devices = AVCaptureDevice::devicesWithMediaType(media_type);

        if devices.is_empty() {
            return Err("No cameras found".into());
        }

        Ok(devices)
    }
}

fn list_cameras() -> Result<(), Box<dyn Error>> {
    unsafe {
        let devices = get_deivces()?;
        // Print all available cameras with their index, name, and unique ID
        println!("Available cameras:");
        for (i, dev) in devices.iter().enumerate() {
            let d = select_camera(i)?;
            capture_img(
                &d,
                &format!("{}_{}_{}", i, dev.localizedName(), dev.uniqueID()),
            )?;

            println!("  [{}] {} (ID: {})", i, dev.localizedName(), dev.uniqueID());
        }
        Ok(())
    }
}

fn select_camera(ind: usize) -> Result<Retained<AVCaptureDevice>, Box<dyn Error>> {
    unsafe {
        let devices = get_deivces()?;

        // Select by index (e.g., index 0 for the first camera, 1 for an external USB webcam)
        let device = devices.objectAtIndex(ind);
        println!("Using camera: {}", device.localizedName());
        Ok(device)
    }
}

fn capture_img(
    device: &Retained<AVCaptureDevice>,
    img_name: &str,
) -> Result<(), Box<dyn std::error::Error>> {
    unsafe {
        // 1. Create the capture session
        let session = AVCaptureSession::new();
        session.setSessionPreset(AVCaptureSessionPresetPhoto);

        // 2. Get the default video camera
        let media_type = AVMediaTypeVideo.ok_or("AVMediaTypeVideo unavailable")?;

        // 3. Create device input and attach it to the session
        let input = AVCaptureDeviceInput::deviceInputWithDevice_error(&device)
            .map_err(|e| format!("Failed to create input: {:?}", e))?;
        let input_base: &AVCaptureInput = &input;

        if session.canAddInput(input_base) {
            session.addInput(input_base);
        } else {
            return Err("Cannot add camera input to session".into());
        }

        // 4. Configure AVCaptureStillImageOutput for JPEG
        let output = AVCaptureStillImageOutput::new();
        let codec_key = AVVideoCodecKey.ok_or("AVVideoCodecKey unavailable")?;
        let jpeg_val = NSString::from_str("jpeg");

        let settings =
            NSDictionary::from_slices(&[codec_key], &[&*jpeg_val as &objc2::runtime::AnyObject]);
        output.setOutputSettings(settings.cast_unchecked());

        let output_base: &AVCaptureOutput = &output;
        if session.canAddOutput(output_base) {
            session.addOutput(output_base);
        } else {
            return Err("Cannot add still image output to session".into());
        }

        // 5. Start the camera stream and allow auto-exposure to settle
        session.startRunning();
        thread::sleep(Duration::from_millis(800));

        // 6. Find the active video connection
        let connection: Retained<AVCaptureConnection> = output
            .connectionWithMediaType(media_type)
            .ok_or("No active video connection")?;

        // 7. Capture the frame asynchronously via an Objective-C completion block
        let (tx, rx) = mpsc::channel::<Result<Retained<NSData>, String>>();

        let handler = RcBlock::new(
            move |sample_buffer: *mut opaqueCMSampleBuffer, error: *mut NSError| {
                if !error.is_null() {
                    let err_desc = (*error).localizedDescription().to_string();
                    let _ = tx.send(Err(err_desc));
                    return;
                }

                if sample_buffer.is_null() {
                    let _ = tx.send(Err("Received null sample buffer".into()));
                    return;
                }

                let data: Option<Retained<NSData>> = msg_send![
                    AVCaptureStillImageOutput::class(),
                    jpegStillImageNSDataRepresentation: sample_buffer
                ];

                match data {
                    Some(jpeg) => {
                        let _ = tx.send(Ok(jpeg));
                    }
                    None => {
                        let _ = tx.send(Err("Failed to convert buffer to JPEG NSData".into()));
                    }
                }
            },
        );

        let _: () = msg_send![
            &*output,
            captureStillImageAsynchronouslyFromConnection: &*connection,
            completionHandler: &*handler
        ];
        // 8. Wait for the callback and write the JPEG to disk
        let jpeg_data = rx.recv_timeout(Duration::from_secs(5))??;
        session.stopRunning();

        let path = NSString::from_str(&format!("{}.jpg", img_name));
        let url = NSURL::fileURLWithPath(&path);
        jpeg_data.writeToURL_atomically(&url, true);

        println!("Saved {}.jpg ({} bytes)", img_name, jpeg_data.length());
    }

    Ok(())
}
