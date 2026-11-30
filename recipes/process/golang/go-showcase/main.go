package main

import (
	"context"
	"fmt"
	"log"
	"net/http"
	"net/http/pprof"
	"os"
	"os/signal"
	"syscall"
	"time"

	stovekafka "github.com/trendyol/stove/go/stove-kafka"
	stoveprofiler "github.com/trendyol/stove/go/stove-profiler"
	"go.opentelemetry.io/contrib/instrumentation/net/http/otelhttp"
)

func getEnv(key, fallback string) string {
	if v := os.Getenv(key); v != "" {
		return v
	}
	return fallback
}

func main() {
	// Ignore SIGPIPE so log writes to a closed stdout pipe don't kill the process.
	// This ensures clean shutdown (and coverage flush) when run under a process manager.
	signal.Ignore(syscall.SIGPIPE)

	profiler, err := stoveprofiler.StartFromEnv()
	if err != nil {
		log.Fatalf("failed to start Stove profiling: %v", err)
	}

	ctx := context.Background()

	port := getEnv("APP_PORT", "8080")
	dbHost := getEnv("DB_HOST", "localhost")
	dbPort := getEnv("DB_PORT", "5432")
	dbName := getEnv("DB_NAME", "stove")
	dbUser := getEnv("DB_USER", "sa")
	dbPass := getEnv("DB_PASS", "sa")

	shutdownTracing, err := initTracing(ctx, "go-showcase")
	if err != nil {
		log.Fatalf("failed to init tracing: %v", err)
	}
	defer shutdownTracing(ctx)

	connStr := fmt.Sprintf(
		"host=%s port=%s dbname=%s user=%s password=%s sslmode=disable",
		dbHost, dbPort, dbName, dbUser, dbPass,
	)

	db, err := initDB(connStr)
	if err != nil {
		log.Fatalf("failed to connect to database: %v", err)
	}
	defer db.Close()

	// Initialize Stove Kafka bridge (nil in production — zero overhead)
	bridge, err := stovekafka.NewBridgeFromEnv()
	if err != nil {
		log.Fatalf("failed to init stove bridge: %v", err)
	}
	defer bridge.Close()

	// Initialize Kafka producer and consumer
	kafkaLibrary := getEnv("KAFKA_LIBRARY", "sarama")
	brokers := getEnv("KAFKA_BROKERS", "")
	producer, stopKafka, err := initKafka(kafkaLibrary, brokers, db, bridge)
	if err != nil {
		log.Fatalf("failed to init kafka: %v", err)
	}
	defer stopKafka()
	// Flush profiles before dependency cleanup, which can wait on stopped brokers.
	defer profiler.Close()

	mux := http.NewServeMux()
	registerRoutes(mux, db, producer)
	addr := ":" + port
	if os.Getenv("STOVE_HEAP_DIAGNOSTICS") == "true" {
		addr = "127.0.0.1:" + port
		mux.Handle("GET /debug/pprof/heap", pprof.Handler("heap"))
	}

	// Wrap with OTel HTTP instrumentation for automatic span creation
	handler := otelhttp.NewHandler(mux, "http.request")

	server := &http.Server{
		Addr:              addr,
		Handler:           handler,
		ReadHeaderTimeout: 10 * time.Second,
	}

	// Graceful shutdown on SIGTERM/SIGINT
	stop := make(chan os.Signal, 1)
	signal.Notify(stop, syscall.SIGTERM, syscall.SIGINT)

	go func() {
		log.Printf("Go showcase app listening on %s", server.Addr)
		if err := server.ListenAndServe(); err != nil && err != http.ErrServerClosed {
			log.Fatalf("server error: %v", err)
		}
	}()

	<-stop
	log.Println("shutting down...")

	shutdownCtx, cancel := context.WithTimeout(ctx, 5*time.Second)
	defer cancel()

	if err := server.Shutdown(shutdownCtx); err != nil {
		log.Fatalf("shutdown error: %v", err)
	}
	log.Println("server stopped")
}
