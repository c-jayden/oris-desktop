// Find usable face samples. Identity matching stays in Rust with its own
// threshold.
#include <opencv2/core.hpp>
#include <opencv2/imgproc.hpp>
#include <opencv2/objdetect/face.hpp>
#include <opencv2/dnn.hpp>
#include <algorithm>
#include <cmath>
#include <cstring>
#include <exception>
#include <mutex>
#include <stdexcept>
#include <string>
#include <vector>
#ifdef _WIN32
#include "WindowsSupport.h"
#include <filesystem>
#include <fstream>
#include <iterator>
#endif

namespace {
#ifdef _WIN32
// OpenCV's narrow file-path overload does not reliably open Unicode Windows
// paths.
std::vector<unsigned char> model_bytes(const char *path) {
    std::ifstream input(std::filesystem::path(oris_utf16(path)),
                        std::ios::binary | std::ios::ate);
    if (!input)
        throw std::runtime_error("Could not open face model");
    auto size = input.tellg();
    if (size <= 0 || size > 64 * 1024 * 1024)
        throw std::runtime_error("Face model size is invalid");
    std::vector<unsigned char> bytes(static_cast<size_t>(size));
    input.seekg(0);
    if (!input.read(reinterpret_cast<char *>(bytes.data()),
                    static_cast<std::streamsize>(bytes.size())))
        throw std::runtime_error("Could not read face model");
    return bytes;
}
#endif
constexpr float detectionThreshold = 0.65f;
void message(char *error, int capacity, const char *text) {
    if (error && capacity > 0) {
        std::strncpy(error, text, static_cast<size_t>(capacity - 1));
        error[capacity - 1] = '\0';
    }
}
cv::Mat brighten(const cv::Mat &image) {
    // Adjust luminance only; keep skin colors and avoid inventing image detail.
    cv::Mat lab;
    cv::cvtColor(image, lab, cv::COLOR_BGR2Lab);
    std::vector<cv::Mat> channels;
    cv::split(lab, channels);
    cv::createCLAHE(2.0, cv::Size(8, 8))->apply(channels[0], channels[0]);
    cv::merge(channels, lab);
    cv::Mat improved;
    cv::cvtColor(lab, improved, cv::COLOR_Lab2BGR);
    cv::Mat gray;
    cv::cvtColor(improved, gray, cv::COLOR_BGR2GRAY);
    if (cv::mean(gray)[0] < 75.0) {
        cv::Mat lut(1, 256, CV_8U);
        for (int i = 0; i < 256; ++i)
            lut.at<unsigned char>(i) = cv::saturate_cast<unsigned char>(
                255.0 * std::pow(i / 255.0, 0.7));
        cv::LUT(improved, lut, improved);
    }
    return improved;
}
cv::Mat detect(const cv::Ptr<cv::FaceDetectorYN> &detector,
               const cv::Mat &image, int edge) {
    const double scale = std::min(
        1.0, edge / static_cast<double>(std::max(image.cols, image.rows)));
    cv::Mat input, faces;
    cv::resize(image, input, cv::Size(), scale, scale, cv::INTER_AREA);
    detector->setInputSize(input.size());
    detector->detect(input, faces);
    // Map boxes and all five landmarks back to this image's full resolution.
    for (int row = 0; row < faces.rows; ++row)
        for (int column = 0; column < 14; ++column)
            faces.at<float>(row, column) /= static_cast<float>(scale);
    return faces;
}
} // namespace

// 0: usable face; 1: no face; 2: multiple faces; 3: low quality; -1: model
// error. Metrics: confidence, face brightness, preprocessing mode, detected
// face count.
extern "C" int oris_face_embedding(const unsigned char *bgra, int width,
                                   int height, const char *detector_path,
                                   const char *recognizer_path,
                                   float *embedding, float *metrics,
                                   char *error, int error_capacity) {
    if (metrics)
        std::fill(metrics, metrics + 4, 0.0f);
    try {
        if (!bgra || !embedding || !detector_path || !recognizer_path ||
            width <= 0 || height <= 0 || width > 1920 || height > 1920)
            throw std::runtime_error("Invalid camera frame dimensions");
        // Model instances are reused across calls, so detection and embedding extraction share a lock.
        static std::mutex mutex;
        std::lock_guard<std::mutex> guard(mutex);
        static cv::Ptr<cv::FaceDetectorYN> detector;
        static cv::Ptr<cv::FaceRecognizerSF> recognizer;
        static std::string detectorPath, recognizerPath;
        if (!detector || !recognizer || detectorPath != detector_path ||
            recognizerPath != recognizer_path) {
#ifdef _WIN32
            detector = cv::FaceDetectorYN::create(
                "onnx", model_bytes(detector_path), {}, cv::Size(320, 320),
                detectionThreshold, 0.3f, 5000, cv::dnn::DNN_BACKEND_OPENCV,
                cv::dnn::DNN_TARGET_CPU);
            recognizer = cv::FaceRecognizerSF::create(
                "onnx", model_bytes(recognizer_path), {},
                cv::dnn::DNN_BACKEND_OPENCV, cv::dnn::DNN_TARGET_CPU);
#else
            detector = cv::FaceDetectorYN::create(
                detector_path, "", cv::Size(320, 320), detectionThreshold, 0.3f,
                5000, cv::dnn::DNN_BACKEND_OPENCV, cv::dnn::DNN_TARGET_CPU);
            recognizer = cv::FaceRecognizerSF::create(
                recognizer_path, "", cv::dnn::DNN_BACKEND_OPENCV,
                cv::dnn::DNN_TARGET_CPU);
#endif
            detectorPath = detector_path;
            recognizerPath = recognizer_path;
        }
        cv::Mat input(height, width, CV_8UC4,
                      const_cast<unsigned char *>(bgra));
        cv::Mat bgr, faces, chosen;
        cv::cvtColor(input, bgr, cv::COLOR_BGRA2BGR);
        int mode = 0;
        // A smaller detection image helps large, close faces; full size helps
        // small faces.
        for (int edge : {320, 640}) {
            faces = detect(detector, bgr, edge);
            if (faces.rows > 1) {
                if (metrics)
                    metrics[3] = faces.rows;
                return 2;
            }
            if (faces.rows == 1) {
                chosen = bgr;
                break;
            }
        }
        if (faces.empty()) {
            const cv::Mat improved = brighten(bgr);
            for (int edge : {320, 640}) {
                faces = detect(detector, improved, edge);
                if (faces.rows > 1) {
                    if (metrics)
                        metrics[3] = faces.rows;
                    return 2;
                }
                if (faces.rows == 1) {
                    chosen = improved;
                    mode = 1;
                    break;
                }
            }
            if (faces.empty()) {
                // This handles sideways tilt only. Real chin-up views need pose
                // samples.
                for (double angle : {-20.0, 20.0}) {
                    cv::Mat rotated;
                    const auto transform = cv::getRotationMatrix2D(
                        cv::Point2f(bgr.cols / 2.0f, bgr.rows / 2.0f), angle,
                        1.0);
                    cv::warpAffine(improved, rotated, transform,
                                   improved.size(), cv::INTER_LINEAR,
                                   cv::BORDER_CONSTANT);
                    faces = detect(detector, rotated, 320);
                    if (faces.rows > 1) {
                        if (metrics)
                            metrics[3] = faces.rows;
                        return 2;
                    }
                    if (faces.rows == 1) {
                        chosen = rotated;
                        mode = 2;
                        break;
                    }
                }
            }
        }
        if (faces.empty())
            return 1;
        const cv::Mat face = faces.row(0);
        if (metrics) {
            metrics[0] = face.at<float>(0, 14);
            metrics[2] = mode;
            metrics[3] = 1;
        }
        for (int i = 0; i < 15; ++i)
            if (!std::isfinite(face.at<float>(0, i)))
                throw std::runtime_error("Invalid face landmarks");
        const auto bounds =
            cv::Rect2f(face.at<float>(0, 0), face.at<float>(0, 1),
                       face.at<float>(0, 2), face.at<float>(0, 3));
        const auto visible =
            bounds & cv::Rect2f(0, 0, chosen.cols, chosen.rows);
        if (bounds.width < 48 || bounds.height < 48) {
            message(error, error_capacity, "too_small");
            return 3;
        }
        if (visible.area() < bounds.area() * 0.8f) {
            message(error, error_capacity, "cropped_face");
            return 3;
        }
        const auto rightEye =
            cv::Point2f(face.at<float>(0, 4), face.at<float>(0, 5));
        const auto leftEye =
            cv::Point2f(face.at<float>(0, 6), face.at<float>(0, 7));
        if (cv::norm(leftEye - rightEye) < 10) {
            message(error, error_capacity, "extreme_pose");
            return 3;
        }
        cv::Mat aligned, gray, feature;
        recognizer->alignCrop(chosen, face, aligned);
        cv::cvtColor(aligned, gray, cv::COLOR_BGR2GRAY);
        cv::Scalar mean, deviation;
        cv::meanStdDev(gray, mean, deviation);
        if (metrics)
            metrics[1] = static_cast<float>(mean[0]);
        if (mean[0] < 10 || deviation[0] < 6) {
            message(error, error_capacity, "too_dark");
            return 3;
        }
        if (mean[0] < 65 && mode == 0) {
            aligned = brighten(aligned);
            if (metrics)
                metrics[2] = 1;
        }
        recognizer->feature(aligned, feature);
        if (feature.total() != 128)
            throw std::runtime_error("Unexpected SFace embedding dimensions");
        cv::normalize(feature, feature);
        std::memcpy(embedding, feature.ptr<float>(), 128 * sizeof(float));
        return 0;
    } catch (const std::exception &exception) {
        message(error, error_capacity, exception.what());
        return -1;
    }
}
