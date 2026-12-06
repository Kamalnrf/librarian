//! Plays a video or a song in the window. AVFoundation streams it from the relay, asking for the
//! parts it needs as it goes, and hands over each frame of a video, which the window draws in place.

use std::time::{Duration, Instant};

use core_foundation::base::TCFType;
use core_video::pixel_buffer::CVPixelBuffer;
use objc2::{AllocAnyThread, rc::Retained, runtime::AnyObject};
use objc2_av_foundation::{AVPlayer, AVPlayerActionAtItemEnd, AVPlayerItem, AVPlayerItemStatus, AVPlayerItemVideoOutput, AVURLAsset};
use objc2_core_media::CMTime;
use objc2_core_video::{kCVPixelBufferMetalCompatibilityKey, kCVPixelBufferPixelFormatTypeKey, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange};
use objc2_foundation::{MainThreadMarker, NSDictionary, NSNumber, NSString, NSURL};

pub struct Player {
    player: Retained<AVPlayer>,
    item: Retained<AVPlayerItem>,
    output: Retained<AVPlayerItemVideoOutput>,
    /// The frame on screen, in the form the window draws video in.
    pub frame: Option<CVPixelBuffer>,
    /// Until when the frame for where it is now is waited for while it is not playing: the first
    /// one, or the one a seek went to.
    want: Option<Instant>,
}

/// How long a frame is waited for while paused, before the window stops asking.
const WAIT: Duration = Duration::from_secs(2);

impl Player {
    /// Starts playing `url`, signed in with `authorization`, with its pictures when it is a video.
    /// Only on the main thread.
    pub fn play(url: &str, authorization: &str, video: bool) -> Option<Player> {
        let mtm = MainThreadMarker::new()?;
        // SAFETY: each dictionary holds the kinds of value AVFoundation documents for its keys, and
        // the CoreFoundation keys are the same objects as Foundation strings.
        unsafe {
            let url = NSURL::URLWithString(&NSString::from_str(url))?;
            let headers = NSDictionary::<NSString, NSString>::from_slices(&[&*NSString::from_str("Authorization")], &[&*NSString::from_str(authorization)]);
            // How AVFoundation is told to send headers with each request it makes for the file.
            let options = NSDictionary::<NSString, AnyObject>::from_slices(&[&*NSString::from_str("AVURLAssetHTTPHeaderFieldsKey")], &[&*headers as &AnyObject]);
            let asset = AVURLAsset::URLAssetWithURL_options(&url, Some(&options));
            let item = AVPlayerItem::playerItemWithAsset(&asset, mtm);
            // The window draws frames in this form only.
            let format = NSNumber::new_u32(kCVPixelFormatType_420YpCbCr8BiPlanarFullRange);
            let metal = NSNumber::new_bool(true);
            let format_key = &*(kCVPixelBufferPixelFormatTypeKey as *const _ as *const NSString);
            let metal_key = &*(kCVPixelBufferMetalCompatibilityKey as *const _ as *const NSString);
            let attributes = NSDictionary::<NSString, AnyObject>::from_slices(&[format_key, metal_key], &[&*format as &AnyObject, &*metal as &AnyObject]);
            let output = AVPlayerItemVideoOutput::initWithPixelBufferAttributes(AVPlayerItemVideoOutput::alloc(), Some(&attributes));
            item.addOutput(&output);
            let player = AVPlayer::playerWithPlayerItem(Some(&item), mtm);
            player.setActionAtItemEnd(AVPlayerActionAtItemEnd::Pause);
            player.play();
            Some(Player { player, item, output, frame: None, want: video.then(|| Instant::now() + WAIT) })
        }
    }

    pub fn playing(&self) -> bool {
        unsafe { self.player.rate() != 0. }
    }

    pub fn failed(&self) -> bool {
        unsafe { self.item.status() == AVPlayerItemStatus::Failed }
    }

    /// Where it is and how long it is, in seconds. The length is not known until enough is read.
    pub fn time(&self) -> (f64, Option<f64>) {
        let (at, long) = unsafe { (self.item.currentTime().seconds(), self.item.duration().seconds()) };
        (if at.is_finite() { at.max(0.) } else { 0. }, long.is_finite().then_some(long))
    }

    /// Plays or pauses. Played again at the end, it starts over.
    pub fn toggle(&mut self) {
        if self.playing() {
            return unsafe { self.player.pause() };
        }
        if let (at, Some(long)) = self.time() {
            if at >= long - 0.05 {
                self.seek(0.);
            }
        }
        unsafe { self.player.play() };
    }

    /// Goes to a moment exactly, and shows its frame even when paused.
    pub fn seek(&mut self, seconds: f64) {
        unsafe {
            let exactly = CMTime::with_seconds(0., 600);
            self.player.seekToTime_toleranceBefore_toleranceAfter(CMTime::with_seconds(seconds, 600), exactly, exactly);
        }
        self.want = Some(Instant::now() + WAIT);
    }

    /// Takes the frame for now, when there is a new one. Returns whether it should be asked again
    /// on the next frame of the window.
    pub fn pull(&mut self) -> bool {
        unsafe {
            let now = self.item.currentTime();
            if self.output.hasNewPixelBufferForItemTime(now) {
                let mut shows = CMTime::with_seconds(-1., 600);
                if let Some(buffer) = self.output.copyPixelBufferForItemTime_itemTimeForDisplay(now, &mut shows) {
                    // The copy is ours to release, which the wrapper does when it is dropped.
                    let raw = Retained::into_raw(buffer);
                    self.frame = Some(CVPixelBuffer::wrap_under_create_rule(raw.cast()));
                    // A frame left over from before a seek is not the one waited for.
                    if (shows.seconds() - now.seconds()).abs() < 0.25 {
                        self.want = None;
                    }
                }
            }
        }
        !self.failed() && (self.playing() || self.want.is_some_and(|until| Instant::now() < until))
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe { self.player.pause() };
    }
}
