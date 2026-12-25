use std::collections::HashMap;
use std::error::Error;
use std::sync::mpsc;
use std::time::Duration;
use std::{fs, thread};

use chrono::offset::Local;

use clap::{values_t, App, Arg};

use block2::RcBlock;
use chrono::{DateTime, NaiveTime, TimeDelta};
use objc2::{msg_send, rc::Retained, ClassType};
use objc2_av_foundation::{
    AVCaptureConnection, AVCaptureDevice, AVCaptureDeviceInput, AVCaptureInput, AVCaptureOutput,
    AVCaptureSession, AVCaptureSessionPresetPhoto, AVCaptureStillImageOutput, AVMediaTypeVideo,
    AVVideoCodecKey,
};
use objc2_foundation::{NSData, NSDictionary, NSError, NSString};

use objc2::encode::{Encoding, RefEncode};

use regex::Regex;

#[repr(C)]
#[allow(non_camel_case_types)]
struct opaqueCMSampleBuffer {
    _private: [u8; 0],
}

unsafe impl RefEncode for opaqueCMSampleBuffer {
    const ENCODING_REF: Encoding =
        Encoding::Pointer(&Encoding::Struct("opaqueCMSampleBuffer", &[]));
}

fn main() -> Result<(), Box<dyn Error>> {
    let config = Config::init();
    match config {
        Config::List => Ok(list_cameras()?),
        Config::Capture {
            cameras,
            mut ticker,
            names,
        } => {
            let devices_vec = get_deivces()?;
            let mut devices: HashMap<usize, Retained<AVCaptureDevice>> = HashMap::new();
            for c in cameras {
                devices.insert(c, devices_vec[c].clone());
            }

            loop {
                let now = ticker.get_tick_time_blocking();
                for (i, d) in &devices {
                    let img_data = capture_img(&d)?;
                    save_image(&img_data, now, names.get(i).unwrap_or(&i.to_string()))?;
                }
            }
        }
    }
}

fn save_image(
    img_data: &Vec<u8>,
    now: DateTime<Local>,
    parent_dir: &str,
) -> Result<(), Box<dyn Error>> {
    let the_date = now.date_naive();
    let date_str = the_date.format("%Y-%m-%d");
    let dir = format!("{}/{}", parent_dir, date_str);
    fs::create_dir_all(&dir)?;
    let now_str = now.format("%Y-%m-%d_%H-%M-%S");
    fs::write(format!("{}/{}.jpg", dir, now_str), &img_data)?;
    Ok(())
}

struct Ticker {
    timeout: TimeDelta,
    last_frame_moment: Option<DateTime<Local>>,
    sleep_time: SleepTime,
}

impl Ticker {
    fn new(timeout: TimeDelta, sleep_time: SleepTime) -> Self {
        Self {
            timeout,
            last_frame_moment: None,
            sleep_time,
        }
    }

    fn get_tick_time_blocking(&mut self) -> DateTime<Local> {
        let right_now = Local::now();
        if !self.sleep_time.is_awake() {
            let mut diff = self.sleep_time.to - right_now.naive_local().time();
            if diff.as_seconds_f32() < 0.0 {
                diff = TimeDelta::hours(24) + diff;
            }
            thread::sleep(diff.to_std().unwrap());
            return Local::now();
        }

        return match &mut self.last_frame_moment {
            None => {
                let right_now = Local::now();
                self.last_frame_moment = Some(right_now);
                right_now
            }
            Some(last_frame_moment) => {
                let right_now = Local::now();
                let elapsed = right_now - *last_frame_moment;
                let division = elapsed.as_seconds_f64() / self.timeout.as_seconds_f64();
                let multiplicator = division.floor() + 1.0;
                let new_timeout = self.timeout * multiplicator as i32;
                let time_to_sleep = new_timeout - elapsed;

                *last_frame_moment += new_timeout;
                if multiplicator > 1.0 {
                    println!("Skipping a frame at {}", right_now);
                }
                thread::sleep(time_to_sleep.to_std().unwrap());
                *last_frame_moment
            }
        };
    }
}

enum Config {
    List,
    Capture {
        cameras: Vec<usize>,
        ticker: Ticker,
        names: HashMap<usize, String>,
    },
}

impl Config {
    fn init() -> Self {
        let app = App::new("timelapser")
            .version("1.0")
            .arg(
                Arg::with_name("list")
                    // .short("l")
                    .long("list")
                    .takes_value(false)
                    .conflicts_with_all(&["capture", "timeout", "sleep"]),
            )
            .arg(
                Arg::with_name("capture")
                    // .short("c")
                    .long("capture")
                    .value_name("CAMERA")
                    .required(false)
                    .multiple(true)
                    .takes_value(true),
            )
            .arg(
                Arg::with_name("timeout")
                    // .short("t")
                    .long("timeout")
                    .value_name("MINUTES")
                    .required(false)
                    .requires("capture"),
            )
            .arg(
                Arg::with_name("sleep")
                    // .short("s")
                    .long("sleep")
                    .value_name("HH.MM-HH.MM")
                    .required(false)
                    .requires("capture"),
            )
            .arg(
                Arg::with_name("name")
                    .long("name")
                    .value_name("CAM_ID CAM_NAME")
                    .takes_value(true)
                    .multiple(true)
                    .number_of_values(2)
                    .requires("capture"),
            );

        let matches = app.get_matches();

        let names: HashMap<usize, String> = matches
            .values_of("name")
            .map(|vals| {
                let v: Vec<&str> = vals.collect();
                v.chunks_exact(2)
                    .map(|pair| {
                        (
                            pair[0].parse::<usize>().expect("Must be a number"),
                            pair[1].to_owned(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        if matches.is_present("list") {
            return Self::List;
        } else {
            let device_indexes: Vec<usize> =
                values_t!(matches, "capture", usize).expect("Camera must be present");
            let timeout = matches
                .value_of("timeout")
                .unwrap_or("1")
                .parse::<u32>()
                .expect("Bad value for timeout") as i64;
            let timeout = TimeDelta::minutes(timeout);

            let sleep_time = matches.value_of("sleep");
            let sleep_time =
                SleepTime::from_time_str(sleep_time).expect("Bad format for sleep time interval");

            let ticker = Ticker::new(timeout, sleep_time);

            return Self::Capture {
                cameras: device_indexes,
                ticker,
                names: names,
            };
        }
    }
}

#[derive(Debug, PartialEq)]
struct SleepTime {
    from: NaiveTime,
    to: NaiveTime,
}

impl SleepTime {
    fn from_time_str(sleep_time_str: Option<&str>) -> Option<Self> {
        match sleep_time_str {
            None => {
                return Some(SleepTime {
                    from: NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
                    to: NaiveTime::from_hms_opt(0, 0, 0).unwrap(),
                })
            }
            Some(sleep_time_str) => {
                let re = Regex::new(
                    r"(?P<from_h>\d{1,2}).(?P<from_m>\d{2})-(?P<to_h>\d{1,2}).(?P<to_m>\d{2})",
                )
                .expect("Invalid regex, dude");
                if let Some(caps) = re.captures(sleep_time_str) {
                    let parse = |s: &str| -> Option<u32> { caps[s].parse::<u32>().ok() };

                    let from = NaiveTime::from_hms_opt(parse("from_h")?, parse("from_m")?, 0)?;
                    let to = NaiveTime::from_hms_opt(parse("to_h")?, parse("to_m")?, 0)?;
                    return Some(Self { from, to });
                } else {
                    println!("Wrong format for sleep time: must be HH.MM-HH.MM");
                    return None;
                }
            }
        }
    }

    fn is_awake(&self) -> bool {
        !self.internal_should_sleep(Local::now().time())
    }

    fn internal_should_sleep(&self, time: NaiveTime) -> bool {
        if self.from > self.to {
            return time > self.from || time < self.to;
        } else if self.from < self.to {
            return time > self.from && time < self.to;
        }
        // if both are equal, we don't sleep
        false
    }
}

fn get_deivces() -> Result<Vec<Retained<AVCaptureDevice>>, Box<dyn Error>> {
    unsafe {
        let media_type = AVMediaTypeVideo.ok_or("AVMediaTypeVideo unavailable")?;

        #[allow(deprecated)]
        let devices = AVCaptureDevice::devicesWithMediaType(media_type);

        if devices.is_empty() {
            return Err("No cameras found".into());
        }

        let mut devices: Vec<Retained<AVCaptureDevice>> = devices.iter().collect();
        devices.sort_by_key(|x| x.uniqueID());

        Ok(devices)
    }
}

fn list_cameras() -> Result<(), Box<dyn Error>> {
    unsafe {
        let devices = get_deivces()?;
        // Print all available cameras with their index, name, and unique ID
        println!("Available cameras:");
        for (i, dev) in devices.iter().enumerate() {
            let img_data = capture_img(&dev)?;
            fs::write(
                format!("{}_{}_{}.jpg", i, dev.localizedName(), dev.uniqueID()),
                &img_data,
            )?;

            println!("  [{}] {} (ID: {})", i, dev.localizedName(), dev.uniqueID());
        }
        Ok(())
    }
}

fn capture_img(device: &Retained<AVCaptureDevice>) -> Result<Vec<u8>, Box<dyn std::error::Error>> {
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
        let rust_data = jpeg_data.to_vec();
        Ok(rust_data)
    }
}

#[cfg(test)]
mod test {
    use super::*;
    #[test]
    fn test_sleep_time_from_time_str() {
        let sleep_time = SleepTime::from_time_str(Some("22.00-08.00")).expect("Must be Some");
        assert_eq!(
            sleep_time,
            SleepTime {
                from: NaiveTime::from_hms_opt(22, 00, 00).unwrap(),
                to: NaiveTime::from_hms_opt(8, 00, 00).unwrap(),
            }
        );

        SleepTime::from_time_str(Some("22.00-8.00")).expect("Must accept single digit hours");
        assert_eq!(None, SleepTime::from_time_str(Some("25.00-8.00")));
    }

    #[test]
    fn test_sleep_time_should_sleep() {
        let sleep_time = SleepTime::from_time_str(Some("22.00-08.00")).expect("Must be Some");
        assert_eq!(
            true,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(22, 0, 1).unwrap())
        );
        assert_eq!(
            true,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(07, 59, 59).unwrap())
        );
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(22, 00, 00).unwrap())
        );
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(8, 00, 00).unwrap())
        );
    }
    #[test]
    fn test_sleep_time_should_sleep_2() {
        let sleep_time = SleepTime::from_time_str(Some("8.00-22.00")).expect("Must be Some");
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(22, 0, 0).unwrap())
        );
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(08, 00, 00).unwrap())
        );
        assert_eq!(
            true,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(21, 59, 59).unwrap())
        );
        assert_eq!(
            true,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(8, 00, 01).unwrap())
        );
    }
    #[test]
    fn test_sleep_time_should_sleep_3() {
        let sleep_time = SleepTime::from_time_str(Some("8.00-8.00")).expect("Must be Some");
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(8, 0, 0).unwrap())
        );
        assert_eq!(
            false,
            sleep_time.internal_should_sleep(NaiveTime::from_hms_opt(09, 00, 00).unwrap())
        );
    }
}
