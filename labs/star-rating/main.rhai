// Labs v1. Choices are stored as 1-based numbers. Keep this order stable.
// Edit, save, then use Settings > Flutto Labs > Reload.
let choices = [];
let stars = "";
for n in 1..=5 {
    stars += "★";
    choices.push(stars);
}
#{
    title: "labs.rating",
    width: 100,
    choices: choices,
    folders: true,
    extensions: ["jpg", "jpeg", "jpe", "tif", "tiff", "png", "webp", "bmp", "gif", "heic", "avif", "mp3", "wav", "flac", "wma", "m4a", "mp4", "m4v", "mov", "avi", "wmv", "mkv", "webm"]
}
